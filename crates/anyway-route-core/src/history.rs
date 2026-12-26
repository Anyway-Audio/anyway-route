// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The event history: the newest thousand events in memory, each also appended to a log file if
//! there is one. The ring is the device core's (`anyway_control_face::History`), which the face
//! serves as AnywayDevice's GetHistory; each line carries who made it (its `Source`: the
//! session's for an edit over AES70, the engine's own otherwise). The log is kept under
//! LOG_LIMIT by starting it afresh, the full one renamed with a ".1" suffix (replacing an older
//! one). A log that cannot be written is said once and left; the history goes on in memory.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use anyway_control_device::model::OcaTime;
use anyway_control_face::{FaceTime, HistoryLine, Source, TimeSource};

pub const HISTORY_LEN: usize = 1000;
/// The log file is started afresh, the full one kept as `<log>.1`, before it would pass this.
pub const LOG_LIMIT: u64 = 1 << 20;

/// One line, as the engine reads it back.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub seq: u64,
    pub unix_ms: u64,
    /// 0 = the engine.
    pub subscription: u32,
    pub line: String,
    /// Who made it.
    pub source: Source,
}

impl From<&HistoryLine> for Event {
    fn from(l: &HistoryLine) -> Event {
        Event {
            seq: l.seq,
            unix_ms: l.time.epoch_ms(),
            subscription: l.endpoint,
            line: l.line.clone(),
            source: l.source.clone(),
        }
    }
}

/// A time of day in Unix milliseconds as the face carries it: from the system clock (UTC, not
/// TAI), or not set for 0.
pub fn face_time(mono_ms: u64, unix_ms: u64) -> FaceTime {
    if unix_ms == 0 {
        return FaceTime::mono(mono_ms);
    }
    FaceTime {
        mono_ms,
        time: OcaTime {
            negative: false,
            seconds: unix_ms / 1000,
            nanoseconds: (unix_ms % 1000) as u32 * 1_000_000,
        },
        source: TimeSource::System,
    }
}

pub struct History {
    ring: anyway_control_face::History,
    file: Option<File>,
    /// The log's path, and how long it is.
    path: Option<PathBuf>,
    written: u64,
    /// The last line kept for each subscription (0 = the engine), so that one repeated back to
    /// back is kept once.
    /// Each subscription's last line, and who made it.
    last: BTreeMap<u32, (Source, String)>,
    /// Who the next lines are made by: the engine itself unless an edit over AES70 is under way.
    source: Source,
}

/// "YYYY-MM-DDTHH:MM:SS.mmmZ" from unix milliseconds.
pub(crate) fn rfc3339(unix_ms: u64) -> String {
    let ms = unix_ms % 1000;
    let secs = unix_ms / 1000;
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Days since 1970-01-01 to a calendar date (proleptic Gregorian).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{ms:03}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

impl History {
    pub fn new(log: Option<&Path>) -> History {
        let mut h = History {
            ring: anyway_control_face::History::new(HISTORY_LEN),
            file: None,
            path: None,
            written: 0,
            last: BTreeMap::new(),
            source: Source::device(),
        };
        if let Some(p) = log {
            // On a first run the patch file's folder, where the log goes by default, is not
            // made yet (the store makes it at the first save): make it here.
            if let Some(dir) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
                let _ = std::fs::create_dir_all(dir);
            }
            match OpenOptions::new().create(true).append(true).open(p) {
                Ok(f) => {
                    h.written = f.metadata().map_or(0, |m| m.len());
                    h.file = Some(f);
                    h.path = Some(p.to_path_buf());
                }
                Err(e) => {
                    h.push(
                        0,
                        0,
                        format!(
                            "the log file {} cannot be opened ({e}); logging is off",
                            p.display()
                        ),
                    );
                }
            }
        }
        h
    }

    fn push(&mut self, unix_ms: u64, subscription: u32, line: String) {
        let source = self.source.clone();
        self.ring
            .push(face_time(0, unix_ms), subscription, line, source);
    }

    /// Who the lines added from now on are made by (`Source::device()`: the engine itself).
    pub fn set_source(&mut self, source: Source) {
        self.source = source;
    }

    /// Whether the lines are written to a log file.
    pub fn is_logged(&self) -> bool {
        self.file.is_some()
    }

    /// The ring, as the face serves it.
    pub fn ring(&self) -> &anyway_control_face::History {
        &self.ring
    }

    /// Adds a line, unless this subscription's last line already says it, made by the same
    /// source: None then.
    pub fn add(
        &mut self,
        unix_ms: u64,
        subscription: u32,
        line: impl Into<String>,
    ) -> Option<&HistoryLine> {
        // Text from the network (a stream's name) must not reach a terminal, a log line or a
        // controller as a control character: it could forge lines or move the cursor.
        let line: String = line
            .into()
            .chars()
            .map(|c| if c.is_control() { '\u{FFFD}' } else { c })
            .collect();
        if self
            .last
            .get(&subscription)
            .is_some_and(|(who, last)| *who == self.source && *last == line)
        {
            return None;
        }
        self.last
            .insert(subscription, (self.source.clone(), line.clone()));
        let text = format!(
            "{} [{subscription}] {line}{}\n",
            rfc3339(unix_ms),
            by(&self.source)
        );
        if let Err(e) = self.write(text.as_bytes()) {
            self.file = None;
            self.push(
                unix_ms,
                0,
                format!("the log file cannot be written ({e}); logging is off"),
            );
        }
        self.push(unix_ms, subscription, line);
        self.ring.lines().next_back()
    }

    /// Appends to the log, starting it afresh first if this would take it past LOG_LIMIT.
    fn write(&mut self, text: &[u8]) -> std::io::Result<()> {
        let (Some(path), true) = (self.path.as_ref(), self.file.is_some()) else {
            return Ok(());
        };
        let len = text.len() as u64;
        if self.written > 0 && self.written + len > LOG_LIMIT {
            let mut old = path.clone().into_os_string();
            old.push(".1");
            std::fs::rename(path, &old)?;
            self.file = Some(OpenOptions::new().create(true).append(true).open(path)?);
            self.written = 0;
        }
        if let Some(f) = self.file.as_mut() {
            f.write_all(text)?;
        }
        self.written += len;
        Ok(())
    }

    /// The number of the newest line; 0 with none.
    pub fn last_seq(&self) -> u64 {
        self.ring.lines().next_back().map_or(0, |l| l.seq)
    }

    /// Newest first.
    pub fn newest(&self, count: usize) -> Vec<Event> {
        self.ring
            .lines()
            .rev()
            .take(count)
            .map(Event::from)
            .collect()
    }

    /// Those with a higher seq, oldest first.
    pub fn since(&self, seq: u64) -> Vec<Event> {
        self.ring.since(seq).map(Event::from).collect()
    }
}

/// Who made a line, as the log file says it after the line: nothing for the engine itself;
/// else ` (by <name or kind> <principal> via <transport> from <peer>)`, the parts it has.
/// Text from the network (a session's name) is sanitised as the line is.
fn by(source: &Source) -> String {
    if *source == Source::device() {
        return String::new();
    }
    let clean = |t: &str| -> String {
        t.chars()
            .map(|c| if c.is_control() { '\u{FFFD}' } else { c })
            .collect()
    };
    let mut parts = vec![if source.name.is_empty() {
        format!("a source of kind {}", source.kind)
    } else {
        format!("\"{}\"", clean(&source.name))
    }];
    if !source.principal.is_empty() {
        parts.push(clean(&source.principal));
    }
    if source.via != 0 {
        parts.push(format!("via {}", source.via));
    }
    if !source.peer.is_empty() {
        parts.push(format!("from {}", clean(&source.peer)));
    }
    format!(" (by {})", parts.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_keeps_the_newest_thousand() {
        let mut h = History::new(None);
        for i in 0..1005u64 {
            h.add(i, 0, format!("e{i}"));
        }
        let all = h.since(0);
        assert_eq!(all.len(), HISTORY_LEN);
        assert_eq!(all[0].line, "e5");
        let newest = h.newest(2);
        assert_eq!(newest[0].line, "e1004");
        assert_eq!(newest[1].line, "e1003");
        assert_eq!(h.newest(5000).len(), HISTORY_LEN);
    }

    #[test]
    fn since_returns_what_was_added_after() {
        let mut h = History::new(None);
        let a = h.add(1, 1, "a").unwrap().seq;
        h.add(2, 1, "b");
        h.add(3, 2, "c");
        let got = h.since(a);
        assert_eq!(
            got.iter().map(|e| e.line.as_str()).collect::<Vec<_>>(),
            ["b", "c"]
        );
        assert!(h.since(got[1].seq).is_empty());
    }

    #[test]
    fn a_log_that_cannot_be_written_does_not_stop_it() {
        // A folder cannot be opened as a log file.
        let d = std::env::temp_dir().join(format!("anyway-route-hist-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let mut h = History::new(Some(&d));
        h.add(1, 0, "still works");
        let lines: Vec<String> = h.since(0).into_iter().map(|e| e.line).collect();
        assert!(lines.iter().any(|l| l.contains("log")), "{lines:?}");
        assert!(lines.iter().any(|l| l == "still works"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_log_in_a_folder_not_made_yet_is_written() {
        let d = std::env::temp_dir().join(format!("anyway-route-hist-new-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let f = d.join("first-run/patch.log");
        let mut h = History::new(Some(&f));
        h.add(1_700_000_000_123, 0, "first");
        assert_eq!(
            std::fs::read_to_string(&f).unwrap(),
            "2023-11-14T22:13:20.123Z [0] first\n"
        );
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_log_gets_one_line_per_event() {
        let f = std::env::temp_dir().join(format!("anyway-route-hist-{}.log", std::process::id()));
        let _ = std::fs::remove_file(&f);
        let mut h = History::new(Some(&f));
        h.add(1_700_000_000_123, 7, "hello");
        let text = std::fs::read_to_string(&f).unwrap();
        assert_eq!(text, "2023-11-14T22:13:20.123Z [7] hello\n");
        std::fs::remove_file(&f).unwrap();
    }

    #[test]
    fn the_same_line_by_another_source_is_kept_and_the_log_says_who() {
        let f =
            std::env::temp_dir().join(format!("anyway-route-hist-who-{}.log", std::process::id()));
        let _ = std::fs::remove_file(&f);
        let mut h = History::new(Some(&f));
        assert!(h.add(1_700_000_000_123, 7, "disabled").is_some());
        // The same words by the same source: one line.
        assert!(h.add(1_700_000_000_124, 7, "disabled").is_none());
        // By a controller: a line of its own, which the log says it made.
        h.set_source(Source {
            kind: 2,
            principal: "00112233aabbccdd".into(),
            name: "desk\nx".into(),
            via: 1,
            peer: "192.0.2.9:50000".into(),
        });
        assert!(h.add(1_700_000_000_125, 7, "disabled").is_some());
        assert!(h.add(1_700_000_000_126, 7, "disabled").is_none());
        let text = std::fs::read_to_string(&f).unwrap();
        assert_eq!(
            text,
            "2023-11-14T22:13:20.123Z [7] disabled\n\
             2023-11-14T22:13:20.125Z [7] disabled \
             (by \"desk\u{FFFD}x\" 00112233aabbccdd via 1 from 192.0.2.9:50000)\n"
        );
        std::fs::remove_file(&f).unwrap();
    }

    #[test]
    fn control_characters_in_a_line_are_replaced() {
        let f =
            std::env::temp_dir().join(format!("anyway-route-hist-ctl-{}.log", std::process::id()));
        let _ = std::fs::remove_file(&f);
        let mut h = History::new(Some(&f));
        let stored = h
            .add(1, 3, "renamed to a\nb\x1b[31mc\u{85}")
            .unwrap()
            .line
            .clone();
        assert_eq!(stored, "renamed to a\u{FFFD}b\u{FFFD}[31mc\u{FFFD}");
        assert_eq!(h.since(0)[0].line, stored);
        let text = std::fs::read_to_string(&f).unwrap();
        assert_eq!(text.lines().count(), 1, "{text:?}");
        assert!(!text.contains('\x1b'));
        std::fs::remove_file(&f).unwrap();
    }

    #[test]
    fn a_line_repeated_back_to_back_for_one_subscription_is_kept_once() {
        let mut h = History::new(None);
        h.add(1, 1, "failed: socket closed");
        h.add(2, 1, "failed: socket closed");
        h.add(3, 2, "failed: socket closed");
        h.add(4, 0, "discovery: refused");
        h.add(5, 1, "failed: socket closed");
        h.add(6, 0, "discovery: refused");
        h.add(7, 1, "receiving");
        h.add(8, 1, "failed: socket closed");
        let got: Vec<(u32, &str)> = h
            .ring
            .lines()
            .map(|e| (e.endpoint, e.line.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                (1, "failed: socket closed"),
                (2, "failed: socket closed"),
                (0, "discovery: refused"),
                (1, "receiving"),
                (1, "failed: socket closed"),
            ]
        );
    }

    fn scratch(tag: &str) -> std::path::PathBuf {
        let d =
            std::env::temp_dir().join(format!("anyway-route-hist-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_log_is_rotated_once_it_would_pass_a_mebibyte() {
        let d = scratch("rotate");
        let log = d.join("patch.log");
        let old = d.join("patch.log.1");
        let mut h = History::new(Some(&log));
        let line = "x".repeat(1000);
        // About 1.07 MB of lines: one rotation.
        for i in 0..1030u64 {
            h.add(i, (i % 7) as u32 + 1, format!("{i} {line}"));
        }
        let rotated = std::fs::metadata(&old).expect("rotated").len();
        let current = std::fs::metadata(&log).unwrap().len();
        assert!(
            rotated <= LOG_LIMIT && rotated > LOG_LIMIT - 2_000,
            "{rotated}"
        );
        assert!(current < 100_000, "{current}");
        let first_new = std::fs::read_to_string(&log).unwrap();
        // Again: the older copy is replaced, never more than two files.
        for i in 0..1030u64 {
            h.add(i, (i % 7) as u32 + 1, format!("again {i} {line}"));
        }
        let replaced = std::fs::read_to_string(&old).unwrap();
        assert!(
            replaced.starts_with(&first_new[..20]),
            "the .1 is the file before"
        );
        let names: Vec<_> = std::fs::read_dir(&d).unwrap().collect();
        assert_eq!(names.len(), 2);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_log_that_cannot_be_rotated_is_said_once_and_the_history_goes_on() {
        let d = scratch("stuck");
        let log = d.join("patch.log");
        // A folder where the older copy goes: the full log cannot be renamed onto it.
        std::fs::create_dir_all(d.join("patch.log.1").join("in the way")).unwrap();
        let mut h = History::new(Some(&log));
        let line = "y".repeat(1000);
        // Past the limit at about the 1045th line, and well past it after.
        for i in 0..1100u64 {
            h.add(i, 1, format!("{i} {line}"));
        }
        let said: Vec<_> = h
            .since(0)
            .into_iter()
            .filter(|e| e.line.contains("log"))
            .collect();
        assert_eq!(said.len(), 1, "{:?}", said);
        assert!(h.newest(1)[0].line.starts_with("1099 "));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_line_carries_who_made_it_and_its_time() {
        let mut h = History::new(None);
        h.add(1_700_000_000_123, 0, "by the engine");
        let who = Source {
            kind: 3,
            principal: "00112233aabbccdd".into(),
            name: "desk".into(),
            via: 2,
            peer: "192.0.2.9:50000".into(),
        };
        h.set_source(who.clone());
        h.add(1_700_000_000_456, 4, "by a controller");
        h.set_source(Source::device());
        let lines: Vec<_> = h.ring().lines().collect();
        assert_eq!(lines[0].source, Source::device());
        assert_eq!(lines[1].source, who);
        assert_eq!(lines[1].time.epoch_ms(), 1_700_000_000_456);
        assert_eq!(lines[1].time.source, TimeSource::System);
        assert_eq!(h.newest(1)[0].source, who);
        assert_eq!(h.newest(1)[0].unix_ms, 1_700_000_000_456);
    }

    #[test]
    fn rfc3339_handles_leap_days_and_the_epoch() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(rfc3339(1_709_209_599_999), "2024-02-29T12:26:39.999Z");
        assert_eq!(rfc3339(4_102_444_800_000), "2100-01-01T00:00:00.000Z");
    }
}
