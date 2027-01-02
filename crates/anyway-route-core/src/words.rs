// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The sentences the engine sends with a number. They are written in `words/` (its README says
//! how to add or change one), and `scripts/words.sh` makes `words/table.rs` from them: what each
//! place is ([`MESSAGES`]), the English, and the languages built in. The English is made from the
//! same number and details that go out, so that the text and its details cannot disagree. A
//! screen in another language puts the same details in a sentence of its own ([`Said::shown`]).
//! The clock's alerts are here, and that a stream is still heard; the others follow.
//!
//! **The rule.** From the first release whose engine answers GetAlertDetails, these never change
//! for a number: what it means, the order of its details, their kind, whether one is a list, the
//! unit and the sign. New places, or a change in any of these, mean a new number. Not fixed: the
//! wording, the key, the note, and how a value is written. Durations are nanoseconds; for a jump
//! of the leader's time, new minus old (a step forward is positive). `words/messages.txt` is the
//! whole table as it reads; a test compares the two (`ANYWAY_ROUTE_WRITE_MESSAGES=1` writes it).
//!
//! **How a value is written today** (`How`): a number shown to fewer digits than it holds is
//! rounded to the nearest on its f64 value, and an exact half goes to the even digit (`ms1`,
//! `s0`, `min0`, `d1`); `us0` alone sends an exact half away from zero. A screen in another
//! language writes in the unit its sentence uses, rounded to the nearest, and at an exact half the
//! last digit may differ from the English.
//!
//! **A sentence** is whole: an alert's headline is part of it. `{name}` is a place, and one plural
//! may stand around the whole ([`reader`]); how a number is written, unit included, stands beside
//! the place ([`Place::how`]), not in the sentence. The details carry the number as it was
//! measured, not rounded, except a decimal, which is in thousandths, at most 1.5 of them off, and
//! is meant to be shown with one decimal. In the engine's English names stand as they are:
//! nothing there cleans them, so it is set as text on a screen, never as HTML.

mod parts;
pub mod reader;
/// The sentences that a screen alone shows (`dante_`, `page_`): they have no number, and no engine sends them.
#[rustfmt::skip]
pub mod screen;
// Made by scripts/words.sh.
#[rustfmt::skip]
mod table;
pub mod told;

pub(crate) use parts::{of_plain, part_entries, said};

/// A line, an event, a refusal or an alert's detail that a test raises needs its number: its words
/// belong in `words/` (its README). With `ANYWAY_ROUTE_WITHOUT_NUMBER` set to a file, all that lack
/// one are written there instead, and the texts given as a `String`, which may be a system's.
#[cfg(test)]
pub(crate) fn without_number(made: &[line::Seg], text: &str) {
    use std::{collections::BTreeSet, io::Write, sync::Mutex};
    /// Words of tests, which no engine says.
    const TESTS: [&str; 7] = [
        "a",
        "b",
        "c",
        "a line",
        "again",
        "still here",
        "of another stream",
    ];
    static SEEN: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    let lacks = parts::lacks(made);
    let Some(path) = std::env::var_os("ANYWAY_ROUTE_WITHOUT_NUMBER") else {
        let a_string = matches!(made, [line::Seg::Other(_)]);
        assert!(
            a_string || lacks.is_empty() || TESTS.contains(&text),
            "words/ lacks {lacks:?}, of: {text}"
        );
        return;
    };
    for shape in lacks {
        if SEEN.lock().unwrap().insert(shape.clone()) {
            let file = std::fs::File::options()
                .append(true)
                .create(true)
                .open(&path);
            let _ = file
                .unwrap()
                .write_all(format!("{shape}\t{text}\n").as_bytes());
        }
    }
}

use crate::entry;
use crate::line::{self, Line};

use reader::{Language, Part, ENGLISH};
pub use table::MESSAGES;

/// What a detail is. More kinds can follow; one that is not known makes the whole sentence unknown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    /// A name a person gave.
    Name = 1,
    /// A clock identity, an address, a PTP domain: shown as it is, always from left to right.
    Literal = 2,
    /// A whole number of things.
    Count = 3,
    /// Nanoseconds.
    Duration = 4,
    /// A plain number, in thousandths.
    Decimal = 5,
}

/// One detail of a message, as it goes to a controller.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Detail {
    /// The place, from 0 in the order of [`Message::places`]. The same slot several times is a
    /// list, in order.
    pub slot: u8,
    /// [`Kind`]'s number.
    pub kind: u8,
    /// Kinds 3 to 5; else 0.
    pub number: i64,
    /// Kinds 1 and 2; else empty.
    pub text: String,
}

/// A message and its details: what an alert says, without the language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    /// [`Message::number`].
    pub message: u16,
    pub details: Vec<Detail>,
}

/// A place in a sentence.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub name: &'static str,
    pub kind: Kind,
    /// How its number is written, unit included; [`How::Plain`] for a text or a whole number.
    pub how: How,
    /// It takes one or more, one after another.
    pub list: bool,
}

/// What the engine sends for a sentence.
#[derive(Clone, Copy, Debug)]
pub struct Message {
    /// From 1000: below that is the device core's.
    pub number: u16,
    pub places: &'static [Place],
}

/// The sentences of a language, by number. One that is missing is shown in English.
#[derive(Clone, Copy, Debug)]
pub struct Words<'a> {
    pub language: &'static Language,
    pub sentences: &'a [(u16, &'a str)],
}

impl<'a> Words<'a> {
    fn sentence(&self, number: u16) -> Option<&'a str> {
        let found = self.sentences.iter().find(|(n, _)| *n == number);
        found.map(|(_, text)| *text)
    }
}

const IN_ENGLISH: Words = Words {
    language: &ENGLISH,
    sentences: table::ENGLISH,
};

/// The languages built in, by tag (`de`, `es-MX`, `en-x-pirate`); English is the engine's own.
pub fn words(tag: &str) -> Option<Words<'static>> {
    let (_, sentences) = table::LANGUAGES.iter().find(|(t, _)| *t == tag)?;
    let language = reader::LANGUAGES.iter().find(|l| l.tag == tag)?;
    Some(Words {
        language,
        sentences,
    })
}

/// A piece of a sentence as a screen shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    /// What it is; None for the sentence's own words.
    pub kind: Option<Kind>,
    /// To be set as text, never as HTML.
    pub text: String,
}

/// A sentence for a screen, and the language it is in: the one asked for, or English.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub language: &'static Language,
    pub pieces: Vec<Piece>,
}

impl Shown {
    fn put(&mut self, kind: Option<Kind>, text: &str) {
        match self.pieces.last_mut() {
            Some(last) if kind.is_none() && last.kind.is_none() => last.text.push_str(text),
            _ => self.pieces.push(Piece {
                kind,
                text: text.into(),
            }),
        }
    }

    /// The sentence as one text, for a place that takes nothing else (a notification, a tray):
    /// each filled place stands apart (U+2066 or U+2068, to U+2069), so that a name or a minus
    /// sign cannot turn the words around it, in whichever direction they run.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for piece in &self.pieces {
            let apart = match piece.kind {
                None => None,
                Some(Kind::Name) => Some('\u{2068}'),
                Some(_) => Some('\u{2066}'),
            };
            out.extend(apart);
            out.push_str(&piece.text);
            out.extend(apart.map(|_| '\u{2069}'));
        }
        out
    }
}

/// Text from the network, safe to show among other words: its direction marks and zero width
/// spaces dropped, and each character that could break or turn a line replaced by U+FFFD.
fn clean(text: &str) -> String {
    let dropped = |c: &char| matches!(c, '\u{61c}' | '\u{200b}' | '\u{200e}' | '\u{200f}');
    let safe = |c: char| match c {
        '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => '\u{fffd}',
        c if c.is_control() => '\u{fffd}',
        c => c,
    };
    text.chars().filter(|c| !dropped(c)).map(safe).collect()
}

/// A sentence of [`screen`] with `values` in its places: a name is never looked at again. A place
/// that none is given for stays as it is.
pub fn fill(sentence: &str, values: &[(&str, &str)]) -> String {
    let mut parts = sentence.split('{');
    let mut out = String::from(parts.next().unwrap_or_default());
    for part in parts {
        let place = part.split_once('}');
        let value = place.and_then(|(name, _)| values.iter().find(|v| v.0 == name));
        match place.zip(value) {
            Some(((_, rest), value)) => out.extend([value.1, rest]),
            None => out.extend(["{", part]),
        }
    }
    out
}

/// How a number is written, the unit included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// Nothing follows: a text, or a whole number.
    Plain,
    /// `ms1`: nanoseconds as ms with one decimal, to the nearest on the f64 value, an exact half to
    /// the even digit.
    Ms1,
    /// `us0`: nanoseconds as whole µs, rounded half away from zero.
    Us0,
    /// `s0`: nanoseconds as whole seconds, to the nearest on the f64 value, an exact half to the
    /// even digit.
    S0,
    /// `min0`: nanoseconds as whole minutes, to the nearest on the f64 value, an exact half to the
    /// even digit.
    Min0,
    /// `len`: nanoseconds as seconds with two decimals from one second on, and as whole ms below it.
    Len,
    /// `d1`: thousandths with one decimal, to the nearest on the f64 value, an exact half to the
    /// even digit.
    D1,
    /// `d`: thousandths with the decimals it needs.
    D,
}

impl How {
    /// Its name in `words/messages.txt`; empty for [`How::Plain`].
    pub fn name(self) -> &'static str {
        match self {
            How::Plain => "",
            How::Ms1 => "ms1",
            How::Us0 => "us0",
            How::S0 => "s0",
            How::Min0 => "min0",
            How::Len => "len",
            How::D1 => "d1",
            How::D => "d",
        }
    }

    pub fn suits(self, kind: Kind) -> bool {
        match self {
            How::Plain => matches!(kind, Kind::Name | Kind::Literal | Kind::Count),
            How::Ms1 | How::Us0 | How::S0 | How::Min0 | How::Len => kind == Kind::Duration,
            How::D1 | How::D => kind == Kind::Decimal,
        }
    }

    pub fn write(self, d: &Detail) -> String {
        let n = d.number as f64;
        match self {
            How::Plain if d.kind == Kind::Count as u8 => d.number.to_string(),
            How::Plain => d.text.clone(),
            How::Ms1 => format!("{:.1} ms", n / 1e6),
            How::Us0 => format!("{} µs", (n / 1e3).round() as i64),
            How::S0 => format!("{:.0} s", n / 1e9),
            How::Min0 => format!("{:.0} min", n / 6e10),
            How::Len if d.number >= 1_000_000_000 => format!("{:.2} s", n / 1e9),
            How::Len => format!("{:.0} ms", n / 1e6),
            How::D1 => format!("{:.1}", n / 1e3),
            How::D => format!("{}", n / 1e3),
        }
    }
}

const UNLOCKED: u16 = 1000;
const LEADER_CHANGED: u16 = 1001;
const LEADER_THRASHING: u16 = 1002;
const LEADER_CONTESTED: u16 = 1003;
const LEADER_STEPPED: u16 = 1004;
const LEADER_STEPPED_SEVERAL: u16 = 1005;
const PATH_DELAY_JUMPED: u16 = 1006;
const PATH_DELAY_JUMPED_SEVERAL: u16 = 1007;
const SYNC_RATE: u16 = 1008;
const MANAGEMENT_REFUSED: u16 = 1009;
const STEP_HELD: u16 = 1010;
const LEADER_REFUSED: u16 = 1011;
const STILL_HEARD: u16 = 1012;
const STILL_HEARD_MANY: u16 = 1013;
const ANOTHER_PTP: u16 = 1014;
const AS_IT_IS: u16 = 1015;
const NAMES: u16 = 1083;
const NAMES_MORE: u16 = 1084;

/// The most details a message has, a list's included: what a controller is given.
pub const DETAILS_MAX: usize = 12;

/// The message of a number.
pub fn message(number: u16) -> Option<&'static Message> {
    MESSAGES.iter().find(|m| m.number == number)
}

impl Message {
    /// Whether `details` fill every place, each with its kind, and once but for a list.
    fn takes(&self, details: &[Detail]) -> bool {
        let known = details.iter().all(|d| {
            let place = self.places.get(usize::from(d.slot));
            place.is_some_and(|p| p.kind as u8 == d.kind)
        });
        known
            && self.places.iter().enumerate().all(|(slot, p)| {
                let n = details
                    .iter()
                    .filter(|d| usize::from(d.slot) == slot)
                    .count();
                n == 1 || n > 1 && p.list
            })
    }
}

impl Said {
    /// The English of it; `None` where the number is not known or the details are not the
    /// message's. One pass over the sentence: what a detail holds is never looked at again, so a
    /// device named `{by}` reads as that.
    pub fn english(&self) -> Option<String> {
        let mut out = String::new();
        self.pieces(&IN_ENGLISH, &mut |_, text| out.push_str(text))?;
        Some(out)
    }

    /// The sentence for a screen in the language of `words`. In English, and wherever that
    /// language lacks the sentence or anything of it is not known here, it is `english`, the
    /// engine's own text, whole. Names are cleaned either way.
    pub fn shown(&self, words: &Words, english: &str) -> Shown {
        let mut shown = Shown {
            language: words.language,
            pieces: Vec::new(),
        };
        let own = *words.language != ENGLISH;
        let mut put = |kind, text: &str| match kind {
            Some(_) => shown.put(kind, &clean(text)),
            None => shown.put(None, text),
        };
        if own && self.pieces(words, &mut put).is_some() {
            return shown;
        }
        Shown {
            language: &ENGLISH,
            pieces: vec![Piece {
                kind: None,
                text: clean(english),
            }],
        }
    }

    /// The same as a line of the log: the names, identities and addresses in it are marked.
    pub fn line(&self) -> Option<Line> {
        let mut line = Line::ours("");
        self.pieces(&IN_ENGLISH, &mut |kind, text| {
            let piece = match kind {
                Some(Kind::Name) => entry!(Info, Engine, "{}", line::name(text)),
                Some(Kind::Literal) if self.message == AS_IT_IS => {
                    entry!(Info, Engine, "{}", line::other(text))
                }
                // A PTP domain is a literal too, and nobody's.
                Some(Kind::Literal) if text.parse::<u8>().is_err() => {
                    entry!(Info, Engine, "{}", line::id(text))
                }
                _ => Line::ours(text),
            };
            line = std::mem::replace(&mut line, Line::ours("")).followed_by(piece);
        })?;
        Some(line.of_said(self.clone()))
    }

    /// Gives the sentence to `put` piece by piece, each detail with its kind. `None` when it
    /// cannot be read: what was put is to be thrown away.
    fn pieces(&self, words: &Words, put: &mut dyn FnMut(Option<Kind>, &str)) -> Option<()> {
        let m = message(self.message)?;
        if !m.takes(&self.details) {
            return None;
        }
        let here = |slot| {
            let details = self.details.iter();
            details.filter(move |d| usize::from(d.slot) == slot)
        };
        // A count of the message's, or how many entries a list has: `clocks_count`.
        let count = |name: &str| {
            let of = |name| m.places.iter().position(|p| p.name == name);
            if let Some(slot) = of(name).filter(|s| m.places[*s].kind == Kind::Count) {
                return here(slot).next().map(|d| d.number);
            }
            let slot = of(name.strip_suffix("_count")?).filter(|s| m.places[*s].list)?;
            i64::try_from(here(slot).count()).ok()
        };
        let language = words.language;
        let sentence = words.sentence(m.number)?;
        let read = reader::read(sentence, language.plural, &count, &mut |part| {
            let name = match part {
                Part::Text(text) => {
                    put(None, text);
                    return Some(());
                }
                Part::Place(name) => name,
            };
            let Some(slot) = m.places.iter().position(|p| p.name == name) else {
                put(Some(Kind::Count), &count(name)?.to_string());
                return Some(());
            };
            let Place { kind, how, .. } = m.places[slot];
            if !how.suits(kind) {
                return None;
            }
            for (i, d) in here(slot).enumerate() {
                if i > 0 {
                    put(None, language.comma);
                }
                let mut text = how.write(d);
                if how != How::Plain && language.decimal != '.' {
                    text = text.replace('.', language.decimal.encode_utf8(&mut [0; 4]));
                }
                put(Some(kind), &text);
            }
            Some(())
        });
        read.ok()
    }

    fn new(message: u16) -> Said {
        Said {
            message,
            details: Vec::new(),
        }
    }

    fn number(mut self, slot: u8, kind: Kind, number: i64) -> Said {
        self.details.push(Detail {
            slot,
            kind: kind as u8,
            number,
            text: String::new(),
        });
        self
    }

    fn ns(self, slot: u8, ns: i64) -> Said {
        self.number(slot, Kind::Duration, ns)
    }

    fn ms(self, slot: u8, ms: u64) -> Said {
        self.ns(slot, whole(ms).saturating_mul(1_000_000))
    }

    fn count(self, slot: u8, n: u64) -> Said {
        self.number(slot, Kind::Count, whole(n))
    }

    fn decimal(self, slot: u8, x: f64) -> Said {
        self.number(slot, Kind::Decimal, thousandths(x))
    }

    fn literal(mut self, slot: u8, text: &str) -> Said {
        self.details.push(Detail {
            slot,
            kind: Kind::Literal as u8,
            number: 0,
            text: text.into(),
        });
        self
    }

    fn name(mut self, slot: u8, text: &str) -> Said {
        self.details.push(Detail {
            slot,
            kind: Kind::Name as u8,
            number: 0,
            text: text.into(),
        });
        self
    }

    fn names(self, slot: u8, all: &[String]) -> Said {
        all.iter().fold(self, |said, text| said.name(slot, text))
    }

    fn literals(self, slot: u8, all: &[String]) -> Said {
        all.iter().fold(self, |said, text| said.literal(slot, text))
    }

    pub fn unlocked() -> Said {
        Said::new(UNLOCKED)
    }

    pub fn leader_changed(from: &str, to: &str) -> Said {
        Said::new(LEADER_CHANGED).literal(0, from).literal(1, to)
    }

    pub fn leader_thrashing(changes: u64, span_ms: u64, clocks: &[String]) -> Said {
        Said::new(LEADER_THRASHING)
            .count(0, changes)
            .ms(1, span_ms)
            .literals(2, clocks)
    }

    pub fn leader_contested(leader: &str) -> Said {
        Said::new(LEADER_CONTESTED).literal(0, leader)
    }

    pub fn leader_stepped(by_ns: i64, leader: &str) -> Said {
        Said::new(LEADER_STEPPED).ns(0, by_ns).literal(1, leader)
    }

    /// The largest step and its leader, how many there were, the last and its leader.
    pub fn leader_stepped_several(
        (by_ns, leader): (i64, &str),
        count: u32,
        (last_ns, last_leader): (i64, &str),
    ) -> Said {
        Said::new(LEADER_STEPPED_SEVERAL)
            .ns(0, by_ns)
            .literal(1, leader)
            .count(2, count.into())
            .ns(3, last_ns)
            .literal(4, last_leader)
    }

    pub fn path_delay_jumped(from_ns: i64, to_ns: i64, leader: &str) -> Said {
        Said::new(PATH_DELAY_JUMPED)
            .ns(0, from_ns)
            .ns(1, to_ns)
            .literal(2, leader)
    }

    /// The newest change, how many there were, and the lowest and highest delay moved to.
    pub fn path_delay_jumped_several(
        (from_ns, to_ns): (i64, i64),
        leader: &str,
        count: u32,
        (low_ns, high_ns): (i64, i64),
    ) -> Said {
        Said::new(PATH_DELAY_JUMPED_SEVERAL)
            .ns(0, from_ns)
            .ns(1, to_ns)
            .literal(2, leader)
            .count(3, count.into())
            .ns(4, low_ns)
            .ns(5, high_ns)
    }

    pub fn sync_rate(rate: f64, stated: f64) -> Said {
        Said::new(SYNC_RATE).decimal(0, rate).decimal(1, stated)
    }

    pub fn management_refused(count: u64, span_ms: u64) -> Said {
        Said::new(MANAGEMENT_REFUSED).count(0, count).ms(1, span_ms)
    }

    pub fn step_held(by_ns: i64, domain: u8) -> Said {
        Said::new(STEP_HELD)
            .ns(0, by_ns)
            .literal(1, &domain.to_string())
    }

    /// What a system or a library says, or a file's reader: in its own words, in every language.
    pub fn as_it_is(text: &str) -> Said {
        Said::new(AS_IT_IS).literal(0, text)
    }

    pub fn another_ptp() -> Said {
        Said::new(ANOTHER_PTP)
    }

    /// `next` is awaited on `outputs`, on which `streams` are still heard: each once, and three named
    /// at the most.
    pub fn still_heard(next: &str, outputs: &[String], streams: &[String]) -> Said {
        let said = match outputs.len() <= 8 {
            true => Said::new(STILL_HEARD).name(0, next).names(1, outputs),
            false => Said::new(STILL_HEARD_MANY)
                .name(0, next)
                .count(1, outputs.len() as u64),
        };
        said.names(2, &streams[..streams.len().min(3)])
    }

    /// `None` for none, or for more than fit a message.
    pub fn leader_refused(clocks: &[String]) -> Option<Said> {
        let fits = (1..=DETAILS_MAX).contains(&clocks.len());
        fits.then(|| Said::new(LEADER_REFUSED).literals(0, clocks))
    }
}

fn whole(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

/// `x` in thousandths: the nearest that reads as `x` does with one decimal. (The nearest alone
/// would round twice: 12.3496 is 12.350 in thousandths, which reads 12.4 or 12.3 by chance.)
pub(crate) fn thousandths(x: f64) -> i64 {
    let near = (x * 1e3).round() as i64;
    let reads = format!("{x:.1}");
    [near, near.saturating_sub(1), near.saturating_add(1)]
        .into_iter()
        .find(|t| format!("{:.1}", *t as f64 / 1e3) == reads)
        .unwrap_or(near)
}

#[cfg(test)]
mod tests;
