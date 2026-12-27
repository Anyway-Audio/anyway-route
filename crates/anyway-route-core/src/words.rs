// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The sentences the engine sends with a number: one table ([`MESSAGES`]), from which the English
//! is made, so that the text and its details cannot disagree. A screen in another language finds
//! its own sentence by the number and puts the same details in it. The clock's alerts are here, and
//! that a stream is still heard; the others follow.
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
//! **A sentence** is whole: an alert's headline is part of it. `{name}` is a place, nothing else;
//! how a number is written, unit included, stands beside the place ([`Place::how`]), not in the
//! sentence. The details carry the number as it was measured, not rounded, except a decimal,
//! which is in thousandths, at most 1.5 of them off, and is meant to be shown with one decimal.
//! Names go in as they are: nothing here cleans them, so what is made here is set as text on a
//! screen, never as HTML.

use crate::entry;
use crate::line::{self, Line};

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

/// What stands in a place, for a translator to see and for the tests.
#[derive(Clone, Copy, Debug)]
pub enum Example {
    Number(i64),
    Text(&'static str),
    /// A list: the place takes one or more, joined by ", ".
    List(&'static [&'static str]),
}

/// A place in a sentence.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub name: &'static str,
    pub kind: Kind,
    /// How its number is written, unit included; [`How::Plain`] for a text or a whole number.
    pub how: How,
    pub example: Example,
}

/// A sentence of the engine's.
#[derive(Clone, Copy, Debug)]
pub struct Message {
    /// From 1000: below that is the device core's.
    pub number: u16,
    /// Its name in files.
    pub key: &'static str,
    pub english: &'static str,
    pub places: &'static [Place],
    /// For a translator.
    pub note: &'static str,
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
    /// `d1`: thousandths with one decimal, to the nearest on the f64 value, an exact half to the
    /// even digit.
    D1,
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
            How::D1 => "d1",
        }
    }

    pub fn suits(self, kind: Kind) -> bool {
        match self {
            How::Plain => matches!(kind, Kind::Name | Kind::Literal | Kind::Count),
            How::Ms1 | How::Us0 | How::S0 | How::Min0 => kind == Kind::Duration,
            How::D1 => kind == Kind::Decimal,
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
            How::D1 => format!("{:.1}", n / 1e3),
        }
    }
}

const fn place(name: &'static str, kind: Kind, example: Example) -> Place {
    Place {
        name,
        kind,
        how: How::Plain,
        example,
    }
}

const fn written(place: Place, how: How) -> Place {
    Place { how, ..place }
}

const fn clock(name: &'static str) -> Place {
    place(
        name,
        Kind::Literal,
        Example::Text("00-1D-C1-FF-FE-12-34-56"),
    )
}

/// Another than [`clock`]'s.
const fn clock_b(name: &'static str) -> Place {
    place(
        name,
        Kind::Literal,
        Example::Text("AC-DE-48-FF-FE-00-00-01"),
    )
}

const fn duration(name: &'static str, how: How, ns: i64) -> Place {
    written(place(name, Kind::Duration, Example::Number(ns)), how)
}

const fn count(name: &'static str, n: i64) -> Place {
    place(name, Kind::Count, Example::Number(n))
}

const fn decimal(name: &'static str, thousandths: i64) -> Place {
    written(
        place(name, Kind::Decimal, Example::Number(thousandths)),
        How::D1,
    )
}

const CLOCKS: Example = Example::List(&["00-1D-C1-FF-FE-12-34-56", "AC-DE-48-FF-FE-00-00-01"]);

const UNLOCKED: u16 = 1000;
const LEADER_CHANGED: u16 = 1001;
const LEADER_THRASHING: u16 = 1002;
const MASTER_CONTESTED: u16 = 1003;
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

/// Every message, in the order of the numbers.
pub const MESSAGES: &[Message] = &[
    Message {
        number: UNLOCKED,
        key: "alert_clock_unlocked",
        english: "the PTP clock is not locked",
        places: &[],
        note: "Locked: the engine's time follows the leader's.",
    },
    Message {
        number: LEADER_CHANGED,
        key: "alert_clock_leader_changed",
        english: "the PTP leader changed: from {from} to {to}",
        places: &[clock("from"), clock_b("to")],
        note: "The leader is the clock every device takes its time from.",
    },
    Message {
        number: LEADER_THRASHING,
        key: "alert_clock_leader_thrashing",
        english: "PTP leader thrashing: {changes} changes in {span}, between {clocks}",
        places: &[
            count("changes", 3),
            duration("span", How::Min0, 600_000_000_000),
            place("clocks", Kind::Literal, CLOCKS),
        ],
        note: "Clocks take the lead from one another again and again. Three changes or more.",
    },
    Message {
        number: MASTER_CONTESTED,
        key: "alert_clock_master_contested",
        english: "PTP leader contested: another host sends as it: {master}: one numbering with two contents, or two at once; the time may be pulled",
        places: &[place(
            "master",
            Kind::Literal,
            Example::Text("00-1D-C1-FF-FE-12-34-56/1"),
        )],
        note: "Somebody sends in the leader's name: its packets have one number and two contents, or two senders send at once. {master} is a clock and its port.",
    },
    Message {
        number: LEADER_STEPPED,
        key: "alert_clock_leader_stepped",
        english: "PTP leader's time jumped: by {by}, same leader {leader}",
        places: &[duration("by", How::Ms1, -120_500_000), clock("leader")],
        note: "The leader stayed, and its time moved at once, forward or back.",
    },
    Message {
        number: LEADER_STEPPED_SEVERAL,
        key: "alert_clock_leader_stepped_several",
        english: "PTP leader's time jumped: by {by}, leader {leader} (the largest of {count} steps; last {last}, leader {last_leader})",
        places: &[
            duration("by", How::Ms1, 200_000_000),
            clock("leader"),
            count("count", 2),
            duration("last", How::Ms1, 1_500_000),
            clock_b("last_leader"),
        ],
        note: "As alert_clock_leader_stepped, more than once: the largest jump, how many, and the last. Two or more.",
    },
    Message {
        number: PATH_DELAY_JUMPED,
        key: "alert_clock_path_delay_jumped",
        english: "PTP path delay jumped: {from} to {to}, leader {leader}",
        places: &[
            duration("from", How::Us0, 25_000),
            duration("to", How::Us0, 2_025_000),
            clock("leader"),
        ],
        note: "How long a packet takes from the leader to here moved at once.",
    },
    Message {
        number: PATH_DELAY_JUMPED_SEVERAL,
        key: "alert_clock_path_delay_jumped_several",
        english: "PTP path delay jumped: {from} to {to}, leader {leader} ({count} changes, between {low} and {high})",
        places: &[
            duration("from", How::Us0, 2_025_000),
            duration("to", How::Us0, 400_000),
            clock("leader"),
            count("count", 2),
            duration("low", How::Us0, 400_000),
            duration("high", How::Us0, 2_025_000),
        ],
        note: "As alert_clock_path_delay_jumped, more than once: the newest change, how many, and the shortest and longest delay moved to. Two or more.",
    },
    Message {
        number: SYNC_RATE,
        key: "alert_clock_sync_rate",
        english: "PTP traffic beyond what the leader states: Syncs from the leader at {rate} a second, {stated} stated",
        places: &[decimal("rate", 64_000), decimal("stated", 8_000)],
        note: "Sync is a PTP message, not translated. The leader says how many it sends a second, and more arrive.",
    },
    Message {
        number: MANAGEMENT_REFUSED,
        key: "alert_clock_management_refused",
        english: "PTP traffic beyond what the leader states: {count} management messages refused for their rate in {span}",
        places: &[count("count", 300), duration("span", How::S0, 10_000_000_000)],
        note: "Management messages are a kind of PTP message. One or more.",
    },
    Message {
        number: STEP_HELD,
        key: "alert_clock_step_held",
        english: "PTP step held: the leader's time moved beyond --ptp-max-step, and the old time is kept: by {by}, domain {domain}",
        places: &[
            duration("by", How::Ms1, 200_000_000),
            place("domain", Kind::Literal, Example::Text("0")),
        ],
        note: "--ptp-max-step is an option of the program, not translated. {domain} is a PTP domain's number.",
    },
    Message {
        number: LEADER_REFUSED,
        key: "alert_clock_leader_refused",
        english: "PTP leader refused: not in the trusted-leader list, so it is not followed: {clocks}",
        places: &[place("clocks", Kind::Literal, CLOCKS)],
        note: "The trusted-leader list names the clocks that may lead. {clocks} are the ones refused, one or more.",
    },
    Message {
        number: STILL_HEARD,
        key: "alert_still_heard",
        english: "{outputs} still on {streams}: {next} has not come",
        places: &[
            place("next", Kind::Name, Example::Text("Stage Left")),
            place("outputs", Kind::Name, Example::List(&["Out 1", "Out 2"])),
            place("streams", Kind::Name, Example::List(&["Desk Mix"])),
        ],
        note: "{next} is the stream chosen for these outputs. Until it is there, what they played before goes on: {streams}, one or more. One of the same name as {next} has its address after it.",
    },
    Message {
        number: STILL_HEARD_MANY,
        key: "alert_still_heard_many",
        english: "{count} outputs still on {streams}: {next} has not come",
        places: &[
            place("next", Kind::Name, Example::Text("Stage Left")),
            count("count", 32),
            place("streams", Kind::Name, Example::List(&["Desk Mix"])),
        ],
        note: "As alert_still_heard, for more outputs than are named. Nine or more.",
    },
    Message {
        number: ANOTHER_PTP,
        key: "alert_clock_another_program",
        english: "another PTP program runs on this computer: only one of them should serve",
        places: &[],
        note: "To serve: to give the time to other devices. Two programs on one computer may not hear each other, and then both give it.",
    },
];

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
                n == 1 || n > 1 && matches!(p.example, Example::List(_))
            })
    }
}

impl Said {
    /// The English of it; `None` where the number is not known or the details are not the
    /// message's. One pass over the sentence: what a detail holds is never looked at again, so a
    /// device named `{by}` reads as that.
    pub fn english(&self) -> Option<String> {
        let mut out = String::new();
        self.pieces(|_, text| out.push_str(text))?;
        Some(out)
    }

    /// The same as a line of the log: the names, identities and addresses in it are marked.
    pub fn line(&self) -> Option<Line> {
        let mut line = Line::ours("");
        self.pieces(|kind, text| {
            let piece = match kind {
                Some(k) if k == Kind::Name as u8 => entry!(Info, Engine, "{}", line::name(text)),
                // A PTP domain is a literal too, and nobody's.
                Some(k) if k == Kind::Literal as u8 && text.parse::<u8>().is_err() => {
                    entry!(Info, Engine, "{}", line::id(text))
                }
                _ => Line::ours(text),
            };
            line = std::mem::replace(&mut line, Line::ours("")).followed_by(piece);
        })?;
        Some(line)
    }

    /// Gives the sentence to `put` piece by piece, each detail with its kind.
    fn pieces(&self, mut put: impl FnMut(Option<u8>, &str)) -> Option<()> {
        let m = message(self.message)?;
        if !m.takes(&self.details) {
            return None;
        }
        let mut rest = m.english;
        while let Some((before, after)) = rest.split_once('{') {
            let (place, after) = after.split_once('}')?;
            let slot = m.places.iter().position(|p| p.name == place)?;
            let how = m.places[slot].how;
            if !how.suits(m.places[slot].kind) {
                return None;
            }
            put(None, before);
            let here = self.details.iter().filter(|d| usize::from(d.slot) == slot);
            for (i, d) in here.enumerate() {
                if i > 0 {
                    put(None, ", ");
                }
                put(Some(d.kind), &how.write(d));
            }
            rest = after;
        }
        put(None, rest);
        Some(())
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

    pub fn master_contested(master: &str) -> Said {
        Said::new(MASTER_CONTESTED).literal(0, master)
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
fn thousandths(x: f64) -> i64 {
    let near = (x * 1e3).round() as i64;
    let reads = format!("{x:.1}");
    [near, near.saturating_sub(1), near.saturating_add(1)]
        .into_iter()
        .find(|t| format!("{:.1}", *t as f64 / 1e3) == reads)
        .unwrap_or(near)
}

#[cfg(test)]
mod tests;
