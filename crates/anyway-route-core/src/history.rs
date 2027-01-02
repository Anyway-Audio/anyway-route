// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The event history: the newest thousand events in memory. The ring is the device core's
//! (`anyway_control_face::History`), which the face serves as AnywayDevice's GetHistory; each line
//! carries who made it (its `Source`: the session's for an edit over AES70, the engine's own
//! otherwise). Each is also handed to the program's log, if there is one ([`Sink`]), which
//! outlives this history and writes in its own time.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use anyway_control_device::model::OcaTime;
use anyway_control_face::{FaceTime, HistoryLine, Source, TimeSource};

use crate::entry;
use crate::line::{id, name, person, Level, Line, Sink};
use crate::words::Said;

pub const HISTORY_LEN: usize = 1000;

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
    /// What each line of the ring says, by number; empty where it has none.
    said: VecDeque<Vec<Said>>,
    log: Option<Arc<dyn Sink>>,
    /// The numbers of the lines that tell of a fault or need attention, as far as the ring goes.
    urgent: VecDeque<u64>,
    /// The last line kept for each subscription (0 = the engine), so that one repeated back to
    /// back is kept once.
    /// Each subscription's last line, and who made it.
    last: BTreeMap<u32, (Source, String)>,
    /// Who the next lines are made by: the engine itself unless an edit over AES70 is under way.
    source: Source,
}

/// "YYYY-MM-DDTHH:MM:SS.mmmZ" from unix milliseconds.
pub fn rfc3339(unix_ms: u64) -> String {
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
    pub fn new(log: Option<Arc<dyn Sink>>) -> History {
        History {
            ring: anyway_control_face::History::new(HISTORY_LEN),
            said: VecDeque::new(),
            log,
            urgent: VecDeque::new(),
            last: BTreeMap::new(),
            source: Source::device(),
        }
    }

    /// Who the lines added from now on are made by (`Source::device()`: the engine itself).
    pub fn set_source(&mut self, source: Source) {
        self.source = source;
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
        line: impl Into<Line>,
    ) -> Option<&HistoryLine> {
        let line: Line = line.into();
        if self
            .last
            .get(&subscription)
            .is_some_and(|(who, last)| *who == self.source && line == **last)
        {
            return None;
        }
        self.last
            .insert(subscription, (self.source.clone(), line.to_string()));
        let source = self.source.clone();
        let (level, text) = (line.level, line.to_string());
        if self.said.len() == HISTORY_LEN {
            self.said.pop_front();
        }
        self.said.push_back(line.numbers());
        if let Some(log) = &self.log {
            log.line(subscription, by(line, &source));
        }
        self.ring
            .push(face_time(0, unix_ms), subscription, text, source);
        if level != Level::Info {
            self.urgent.push_back(self.last_seq());
            if self.urgent.len() > HISTORY_LEN {
                self.urgent.pop_front();
            }
        }
        self.ring.lines().next_back()
    }

    /// What the line that reads `text` says, by number.
    pub fn said(&self, text: &str) -> Option<&[Said]> {
        let mut all = self.ring.lines().rev().zip(self.said.iter().rev());
        let found = all.find(|(l, said)| l.line == text && !said.is_empty());
        found.map(|(_, said)| said.as_slice())
    }

    /// Hands a line to the program's log alone, with who made it.
    pub fn log_only(&self, id: u32, line: Line) {
        if let Some(log) = &self.log {
            log.line(id, by(line, &self.source));
        }
    }

    /// Whether the line of this number tells of a fault or needs attention.
    pub fn is_urgent(&self, seq: u64) -> bool {
        self.urgent.binary_search(&seq).is_ok()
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

/// The line with who made it, as the log says it: nothing for the engine itself; else
/// ` (by <name or kind> <principal> via <transport> from <peer>)`, the parts it has. What somebody
/// did is work, however many lines it takes.
fn by(line: Line, source: &Source) -> Line {
    if *source == Source::device() {
        return line;
    }
    let who = if source.name.is_empty() {
        entry!(Info, Engine, "a source of kind {}", source.kind)
    } else {
        entry!(Info, Engine, "\"{}\"", person(&source.name))
    };
    let principal = Some(&source.principal).filter(|p| !p.is_empty());
    let principal = principal.map(|p| entry!(Info, Engine, " {}", id(p)));
    let via = (source.via != 0).then(|| entry!(Info, Engine, " via {}", source.via));
    let from = Some(&source.peer).filter(|p| !p.is_empty()).map(|p| {
        // The port says nothing of who it is, and is another each time.
        match p.parse::<std::net::SocketAddr>() {
            Ok(peer) => entry!(Info, Engine, " from {}", peer),
            Err(_) => entry!(Info, Engine, " from {}", name(p)),
        }
    });
    line.followed_by(entry!(
        Info,
        Engine,
        " (by {}{}{}{})",
        who,
        principal,
        via,
        from
    ))
    .of_work()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::line::Kind;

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

    #[derive(Default)]
    struct Kept(std::sync::Mutex<Vec<(u32, Line)>>);

    impl Sink for Kept {
        fn line(&self, id: u32, line: Line) {
            self.0.lock().unwrap().push((id, line));
        }
    }

    #[test]
    fn the_same_line_by_another_source_is_kept_and_the_log_says_who() {
        let log = Arc::new(Kept::default());
        let mut h = History::new(Some(log.clone()));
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
        let kept = log.0.lock().unwrap();
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[0], (7, "disabled".into()));
        let line = &kept[1].1;
        assert_eq!(
            *line,
            "disabled (by \"desk\u{FFFD}x\" 00112233aabbccdd via 1 from 192.0.2.9:50000)"
        );
        let marked = line.marks().iter().map(|m| (m.kind, &line[m.start..m.end]));
        assert_eq!(
            marked.collect::<Vec<_>>(),
            [
                (Kind::Person, "desk\u{FFFD}x"),
                (Kind::Id, "00112233aabbccdd"),
                (Kind::Address, "192.0.2.9")
            ]
        );
    }

    #[test]
    fn it_knows_which_lines_are_urgent() {
        let mut h = History::new(None);
        let calm = h.add(1, 1, "receiving").unwrap().seq;
        let line = entry!(Warn, Stream, "missing");
        let urgent = h.add(2, 1, line).unwrap().seq;
        assert!(h.is_urgent(urgent) && !h.is_urgent(calm));
    }

    #[test]
    fn control_characters_in_a_line_are_replaced() {
        let mut h = History::new(None);
        let stored = h
            .add(1, 3, "renamed to a\nb\x1b[31mc\u{85}".to_string())
            .unwrap()
            .line
            .clone();
        assert_eq!(stored, "renamed to a\u{FFFD}b\u{FFFD}[31mc\u{FFFD}");
        assert_eq!(h.since(0)[0].line, stored);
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

    #[test]
    fn a_line_carries_who_made_it_and_its_time() {
        let mut h = History::new(None);
        h.add(1_700_000_000_123, 0, "by the engine".to_string());
        let who = Source {
            kind: 3,
            principal: "00112233aabbccdd".into(),
            name: "desk".into(),
            via: 2,
            peer: "192.0.2.9:50000".into(),
        };
        h.set_source(who.clone());
        h.add(1_700_000_000_456, 4, "by a controller".to_string());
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
