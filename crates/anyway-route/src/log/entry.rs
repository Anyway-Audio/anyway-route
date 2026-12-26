// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! One entry of the log, one line of the file:
//!
//! ```text
//! 41.000204 2026-12-26T15:04:05.123Z +000123.456 W stream [12] no packets from Desk<tab>name:16-20
//! ```
//!
//! The run and the entry's number in it, which are the order whatever the clocks say; the
//! computer's time (`Z`; `~` when the system says that its clock is not synchronised, `?` when it
//! does not say); the seconds since the run began, by a clock nobody can set; how urgent; the
//! area; the subscription or send (0: the engine); the text; and after a tab, which no text can
//! hold, its private parts by their bytes.

use anyway_route_core::history::rfc3339;
use anyway_route_core::line::{Kind, Line, Mark};

/// The most of a text that is kept.
const MOST_TEXT: usize = 1024;

/// When and where an entry stands.
#[derive(Clone, Copy, Debug)]
pub struct Stamp {
    pub run: u32,
    pub number: u64,
    pub wall_ms: u64,
    pub since_ms: u64,
    pub synced: Option<bool>,
}

pub fn write(at: &Stamp, id: u32, line: &Line) -> String {
    let time = rfc3339(at.wall_ms);
    let zone = match at.synced {
        Some(true) => 'Z',
        Some(false) => '~',
        None => '?',
    };
    let (text, marks) = (cut(line), line.marks());
    let mut out = format!(
        "{}.{:06} {}{zone} +{:06}.{:03} {} {} [{id}] {text}",
        at.run,
        at.number,
        time.trim_end_matches('Z'),
        at.since_ms / 1000,
        at.since_ms % 1000,
        line.level.letter(),
        line.area.word(),
    );
    // The end of a text cut short is private if what was cut was.
    let whole = kept(line);
    let end = |m: &Mark| if m.end > whole { text.len() } else { m.end };
    let marks = marks.iter().filter(|m| m.start < text.len());
    let marks: Vec<Mark> = marks.map(|m| Mark { end: end(m), ..*m }).collect();
    if !marks.is_empty() {
        out.push('\t');
        out.push_str(&ranges(&marks));
    }
    out.push('\n');
    out
}

/// The private parts by their bytes: "name:16-20 addr:24-33".
pub fn ranges(marks: &[Mark]) -> String {
    let marks = marks
        .iter()
        .map(|m| format!("{}:{}-{}", m.kind.word(), m.start, m.end));
    marks.collect::<Vec<_>>().join(" ")
}

/// Back from [`ranges`]; None for what is not of that form.
pub fn read_ranges(text: &str) -> Option<Vec<Mark>> {
    let mark = |m: &str| -> Option<Mark> {
        let (kind, range) = m.split_once(':')?;
        let (start, end) = range.split_once('-')?;
        Some(Mark {
            kind: Kind::ALL.into_iter().find(|k| k.word() == kind)?,
            start: start.parse().ok()?,
            end: end.parse().ok()?,
        })
    };
    text.split_whitespace().map(mark).collect()
}

/// How many bytes of the line's own text are kept.
fn kept(line: &str) -> usize {
    if line.len() <= MOST_TEXT {
        return line.len();
    }
    (0..=MOST_TEXT - '…'.len_utf8())
        .rev()
        .find(|n| line.is_char_boundary(*n))
        .unwrap_or(0)
}

fn cut(line: &str) -> String {
    match &line[..kept(line)] {
        whole if whole.len() == line.len() => whole.to_string(),
        part => format!("{part}…"),
    }
}

/// An entry as it stands in the file.
#[derive(Debug)]
pub struct Read<'a> {
    /// All that stands before the text, which is never private.
    pub head: &'a str,
    pub run: u32,
    pub text: &'a str,
    /// The text with its private parts; None when they do not fit it.
    pub line: Option<Line>,
}

/// None for what is no entry: a line cut in half, or damaged.
pub fn read(whole: &str) -> Option<Read<'_>> {
    let (entry, marks) = whole.split_once('\t').unwrap_or((whole, ""));
    let mut at = 0;
    let mut parts = [""; 6];
    for part in &mut parts {
        let len = entry[at..].find(' ')?;
        *part = &entry[at..at + len];
        at += len + 1;
    }
    let [number, time, since, level, area, id] = parts;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let (run, number) = number.split_once('.')?;
    let form = digits(number)
        && time.len() == "2026-12-26T15:04:05.123Z".len()
        && time.bytes().all(|b| b"0123456789-:.TZ~?".contains(&b))
        && since
            .strip_prefix('+')
            .and_then(|s| s.split_once('.'))
            .is_some_and(|(s, ms)| digits(s) && digits(ms))
        && matches!(level, "E" | "W" | "I")
        && area.bytes().all(|b| b.is_ascii_lowercase())
        && id
            .strip_prefix('[')
            .and_then(|i| i.strip_suffix(']'))
            .is_some_and(digits);
    if !form {
        return None;
    }
    let text = &entry[at..];
    Some(Read {
        head: &entry[..at],
        run: run.parse().ok()?,
        text,
        line: read_ranges(marks).and_then(|m| Line::read(text, m)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyway_route_core::entry;
    use anyway_route_core::line::name;

    const AT: Stamp = Stamp {
        run: 41,
        number: 204,
        wall_ms: 1_700_000_000_123,
        since_ms: 123_456,
        synced: Some(true),
    };

    #[test]
    fn an_entry_is_read_as_it_was_written() {
        let line = entry!(Warn, Stream, "no packets from {} now", name("Desk 名"));
        let text = write(&AT, 12, &line);
        assert_eq!(
            text,
            "41.000204 2023-11-14T22:13:20.123Z +000123.456 W stream [12] no packets from Desk 名 now\tname:16-24\n"
        );
        let read = read(text.trim_end()).unwrap();
        assert_eq!((read.run, read.text), (41, line.as_str()));
        assert_eq!(read.line.unwrap().marks(), line.marks());
        let unknown = Stamp { synced: None, ..AT };
        assert!(write(&unknown, 0, &line).contains(".123? +"));
    }

    #[test]
    fn a_long_text_is_cut_and_what_was_private_stays_marked() {
        let long = "名".repeat(1000);
        let line = entry!(Info, Engine, "from {} to {}", name(&long), name("b"));
        let text = write(&AT, 0, &line);
        assert!(text.len() < MOST_TEXT + 120);
        let read = read(text.trim_end()).unwrap();
        let marks = read.line.unwrap().marks().to_vec();
        assert_eq!(marks.len(), 1);
        assert_eq!((marks[0].start, marks[0].end), (5, read.text.len()));
    }

    #[test]
    fn what_is_no_entry_is_not_read() {
        let whole = write(&AT, 0, &"stopping".into());
        for n in 0..whole.len() - "stopping\n".len() {
            assert!(read(&whole[..n]).is_none(), "{}", &whole[..n]);
        }
        assert!(read("\0\0\0\0").is_none());
        // Ranges that do not fit: read, and private as a whole.
        let bad = format!("{}\tname:2-900", whole.trim_end());
        assert!(read(&bad).unwrap().line.is_none());
        let odd = format!("{}\tnobody:0-1", whole.trim_end());
        assert!(read(&odd).unwrap().line.is_none());
    }
}
