//! The event history: the newest thousand events in memory, each also appended to a log file if there is one.

use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;

pub const HISTORY_LEN: usize = 1000;

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub seq: u64,
    pub unix_ms: u64,
    /// 0 = the engine.
    pub subscription: u32,
    pub line: String,
}

pub struct History {
    events: VecDeque<Event>,
    next_seq: u64,
    file: Option<File>,
}

/// "YYYY-MM-DDTHH:MM:SS.mmmZ" from unix milliseconds.
fn rfc3339(unix_ms: u64) -> String {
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
            events: VecDeque::new(),
            next_seq: 1,
            file: None,
        };
        if let Some(p) = log {
            match OpenOptions::new().create(true).append(true).open(p) {
                Ok(f) => h.file = Some(f),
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
        let seq = self.next_seq;
        self.next_seq += 1;
        if self.events.len() == HISTORY_LEN {
            self.events.pop_front();
        }
        self.events.push_back(Event {
            seq,
            unix_ms,
            subscription,
            line,
        });
    }

    pub fn add(&mut self, unix_ms: u64, subscription: u32, line: impl Into<String>) -> &Event {
        // Text from the network (a stream's name) must not reach a terminal, a log line or a
        // controller as a control character: it could forge lines or move the cursor.
        let line: String = line
            .into()
            .chars()
            .map(|c| if c.is_control() { '\u{FFFD}' } else { c })
            .collect();
        if let Some(f) = self.file.as_mut() {
            let text = format!("{} [{subscription}] {line}\n", rfc3339(unix_ms));
            if let Err(e) = f.write_all(text.as_bytes()) {
                self.file = None;
                self.push(
                    unix_ms,
                    0,
                    format!("the log file cannot be written ({e}); logging is off"),
                );
            }
        }
        self.push(unix_ms, subscription, line);
        self.events.back().expect("just pushed")
    }

    /// Newest first.
    pub fn newest(&self, count: usize) -> Vec<Event> {
        self.events.iter().rev().take(count).cloned().collect()
    }

    /// Those with a higher seq, oldest first.
    pub fn since(&self, seq: u64) -> Vec<Event> {
        self.events
            .iter()
            .filter(|e| e.seq > seq)
            .cloned()
            .collect()
    }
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
        let a = h.add(1, 1, "a").seq;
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
        let d = std::env::temp_dir().join(format!("cielo-hist-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let mut h = History::new(Some(&d));
        h.add(1, 0, "still works");
        let lines: Vec<String> = h.since(0).into_iter().map(|e| e.line).collect();
        assert!(lines.iter().any(|l| l.contains("log")), "{lines:?}");
        assert!(lines.iter().any(|l| l == "still works"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_log_gets_one_line_per_event() {
        let f = std::env::temp_dir().join(format!("cielo-hist-{}.log", std::process::id()));
        let _ = std::fs::remove_file(&f);
        let mut h = History::new(Some(&f));
        h.add(1_700_000_000_123, 7, "hello");
        let text = std::fs::read_to_string(&f).unwrap();
        assert_eq!(text, "2023-11-14T22:13:20.123Z [7] hello\n");
        std::fs::remove_file(&f).unwrap();
    }

    #[test]
    fn control_characters_in_a_line_are_replaced() {
        let f = std::env::temp_dir().join(format!("cielo-hist-ctl-{}.log", std::process::id()));
        let _ = std::fs::remove_file(&f);
        let mut h = History::new(Some(&f));
        let stored = h.add(1, 3, "renamed to a\nb\x1b[31mc\u{85}").line.clone();
        assert_eq!(stored, "renamed to a\u{FFFD}b\u{FFFD}[31mc\u{FFFD}");
        assert_eq!(h.since(0)[0].line, stored);
        let text = std::fs::read_to_string(&f).unwrap();
        assert_eq!(text.lines().count(), 1, "{text:?}");
        assert!(!text.contains('\x1b'));
        std::fs::remove_file(&f).unwrap();
    }

    #[test]
    fn rfc3339_handles_leap_days_and_the_epoch() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(rfc3339(1_709_209_599_999), "2024-02-29T12:26:39.999Z");
        assert_eq!(rfc3339(4_102_444_800_000), "2100-01-01T00:00:00.000Z");
    }
}
