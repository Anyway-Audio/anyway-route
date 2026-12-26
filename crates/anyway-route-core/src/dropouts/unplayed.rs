// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What arrives and is not played: said while it lasts.
//!
//! Each stream has a state of its own, with its own beginning and end. The rule: **a stream of
//! which nothing has been played for [`UNPLAYED_MS`] though its packets arrive ([`FIRST_MS`] for one
//! that has just begun) is in a line that has not ended**, until it is played again or received
//! no more. The time counts from when the sound stopped, or, if that is later, from when its
//! packets came back or the engine made the sound card again: a new sound takes a moment to
//! begin. (What is counted as a dropout has its whole length all the same.) How it is said is another matter: those that fall silent at once (a card that takes
//! no sound) share a line, which then says which of them are played again and which are not. One
//! that falls silent later has a line of its own, whatever the others do.
//!
//! One that comes and goes does not turn the history over: when it falls silent again within
//! [`LINE_EVERY_MS`] of being played again, that is said, and its end only once it has been played
//! for as long as that without a break.

use std::collections::{BTreeMap, BTreeSet};

use super::{length, LINE_EVERY_MS};

/// Packets arrived and nothing of them played for this long is said while it lasts.
pub const UNPLAYED_MS: u64 = 2_000;
/// The same for a subscription of which nothing was played yet since it began receiving.
pub const FIRST_MS: u64 = 5_000;
/// One that is to be said takes with it those that would be this much later, and one that is
/// played again waits this long for others: what befalls all at once does not reach each in the
/// same pass.
const TOGETHER_MS: u64 = 500;
/// Packets have come if one did this lately.
const LATELY_MS: u64 = 1_000;
/// The streams a line names; the rest are counted.
const NAMED: usize = 3;

/// A time in which nothing of a stream was played, now over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Period {
    pub since_ms: u64,
    pub ms: u64,
    /// Packets came all along: never none for [`LATELY_MS`].
    pub arriving: bool,
    /// Nothing was played before it since the subscription began receiving.
    pub first: bool,
    /// It is, or was, in a line.
    pub said: bool,
}

#[derive(Clone, Copy, Debug)]
struct Silent {
    since_ms: u64,
    arriving: bool,
    /// Nothing was played before it since the subscription began receiving.
    first: bool,
}

impl Silent {
    /// Its length by `now_ms`, for the longest kept: 0 if packets stopped in it, or if it is a
    /// stream's first moments.
    fn kept_ms(&self, now_ms: u64) -> u64 {
        let ms = now_ms.saturating_sub(self.since_ms);
        let counts = self.arriving && (!self.first || ms >= FIRST_MS);
        if counts {
            ms
        } else {
            0
        }
    }
}

/// A stream that is in a line.
#[derive(Clone, Copy, Debug)]
struct Said {
    /// The line, by its number.
    line: u64,
    /// How long nothing was played, in all, and in how many times.
    ms: u64,
    times: u32,
    /// It came and went: it leaves the line only once it has been played without a break.
    steady: bool,
}

#[derive(Debug, Default)]
struct Stream {
    receiving: bool,
    heard: bool,
    packet_ms: Option<u64>,
    /// Since when its packets come, with no break of [`LATELY_MS`].
    coming_ms: u64,
    silent: Option<Silent>,
    played_since_ms: u64,
    said: Option<Said>,
    /// When it last left a line.
    left_ms: Option<u64>,
    longest_ms: u64,
}

/// A line that has not ended, for the streams that fell silent at once.
#[derive(Debug)]
struct Line {
    many: usize,
    /// Those of which nothing is played yet, and those it was last said to be.
    of: BTreeSet<u32>,
    left: BTreeSet<u32>,
    longest_ms: u64,
    /// One was not played again but received no more.
    stopped: bool,
    /// Since when some are played again and not said to be.
    back_ms: Option<u64>,
    /// When it was last said that some are.
    told_ms: Option<u64>,
}

#[derive(Debug, Default)]
pub struct Unplayed {
    streams: BTreeMap<u32, Stream>,
    /// The lines that have not ended, by number: of one stream alone, or of several.
    lines: BTreeMap<u64, Line>,
    number: u64,
    /// When the engine last made the sound card.
    card_ms: u64,
    /// How many streams a line names, for a test that reads the lines; 0: [`NAMED`].
    named: usize,
}

impl Unplayed {
    /// The subscription begins to receive.
    pub fn begin(&mut self, id: u32) {
        let s = self.streams.entry(id).or_default();
        s.receiving = true;
        s.heard = false;
        s.silent = None;
    }

    /// The engine made the sound card, at first or again.
    pub fn card_made(&mut self, now_ms: u64) {
        self.card_ms = now_ms;
    }

    /// A pass from `last_ms` to `now_ms`: whether packets of it `came`, and whether anything of
    /// it was `played`. The time without that ended with it, if one did, and what to say of it.
    pub fn pass(
        &mut self,
        id: u32,
        (last_ms, now_ms): (u64, u64),
        came: bool,
        played: bool,
    ) -> (Option<Period>, Option<String>) {
        let s = self.streams.entry(id).or_default();
        if came {
            let long = |since: u64| now_ms.saturating_sub(since) >= LATELY_MS;
            if s.packet_ms.is_none_or(long) {
                // In a pass that took that long nobody saw when they came.
                s.coming_ms = if long(last_ms) { now_ms } else { last_ms };
            }
            s.packet_ms = Some(now_ms);
        }
        if !s.receiving {
            return (None, None);
        }
        if !played {
            let first = !s.heard;
            let silent = s.silent.get_or_insert(Silent {
                since_ms: last_ms,
                arriving: true,
                first,
            });
            // Not at each pass: what holds up the card may hold up the receiving too, a moment.
            silent.arriving &= s
                .packet_ms
                .is_some_and(|at| now_ms.saturating_sub(at) < LATELY_MS);
            return (None, None);
        }
        s.heard = true;
        let period = s.end_silence(last_ms);
        if period.is_some() {
            s.played_since_ms = last_ms;
        }
        let rested = now_ms.saturating_sub(s.played_since_ms) >= LINE_EVERY_MS;
        let leaves = s.said.is_some_and(|said| !said.steady || rested);
        let line = if leaves {
            self.leave(id, now_ms, true)
        } else {
            None
        };
        (period, line)
    }

    /// It is received no more, or not by its own state.
    pub fn stop(&mut self, id: u32, now_ms: u64) -> (Option<Period>, Option<String>) {
        let Some(s) = self.streams.get_mut(&id) else {
            return (None, None);
        };
        s.receiving = false;
        let period = s.end_silence(now_ms);
        (period, self.leave(id, now_ms, false))
    }

    /// The subscription is gone.
    pub fn remove(&mut self, id: u32) {
        self.streams.remove(&id);
        for line in self.lines.values_mut() {
            line.stopped |= line.of.remove(&id);
        }
    }

    /// The longest time in which packets of it arrived all along and nothing was played, one
    /// that goes on included.
    pub fn longest_ms(&self, id: u32, now_ms: u64) -> u64 {
        self.streams.get(&id).map_or(0, |s| {
            let on = s.silent.map_or(0, |silent| silent.kept_ms(now_ms));
            s.longest_ms.max(on)
        })
    }

    /// Whether nothing of it is played now though its packets arrive, for as long as is said.
    pub fn is_silent(&self, id: u32, now_ms: u64) -> bool {
        self.streams
            .get(&id)
            .is_some_and(|s| s.is_silent(now_ms, 0, self.card_ms))
    }

    /// The streams that are in a line that has not ended.
    #[cfg(test)]
    pub fn open(&self) -> BTreeSet<u32> {
        let all = self.lines.values();
        all.flat_map(|l| l.of.iter().copied()).collect()
    }

    /// Takes it out of its line, if it is in one; what to say if that was its own.
    fn leave(&mut self, id: u32, now_ms: u64, again: bool) -> Option<String> {
        let s = self.streams.get_mut(&id)?;
        let said = s.said.take()?;
        s.left_ms = Some(now_ms);
        let line = self.lines.get_mut(&said.line)?;
        line.of.remove(&id);
        if line.many == 1 {
            self.lines.remove(&said.line);
            let times = match said.times {
                0 | 1 => String::new(),
                n => format!(" in {n} times"),
            };
            let ms = length(said.ms);
            return Some(match again {
                true => format!("played again, after {ms}{times}"),
                false => format!("it stopped receiving; nothing of it was played for {ms}{times}"),
            });
        }
        line.longest_ms = line.longest_ms.max(said.ms);
        line.stopped |= !again;
        line.back_ms.get_or_insert(now_ms);
        None
    }

    /// What is due after a pass, for each stream or for the engine (0). `name` gives a stream's.
    pub fn tick(&mut self, now_ms: u64, name: &dyn Fn(u32) -> String) -> Vec<(u32, String)> {
        let mut said = Vec::new();
        let named = if self.named == 0 { NAMED } else { self.named };
        let name = |of: &BTreeSet<u32>| names(of, name, named);
        self.lines.retain(|_, l| l.tell(now_ms, &name, &mut said));
        let card_ms = self.card_ms;
        let due = |early_ms: u64| {
            let all = self.streams.iter();
            let due = all.filter(move |(_, s)| s.is_due(now_ms, early_ms, card_ms));
            due.map(|(id, _)| *id).collect::<BTreeSet<u32>>()
        };
        if due(0).is_empty() {
            return said;
        }
        let of = due(TOGETHER_MS);
        self.number += 1;
        let mut again = false;
        for id in &of {
            if let Some(s) = self.streams.get_mut(id) {
                let left = s.left_ms.take();
                let steady = left.is_some_and(|t| now_ms.saturating_sub(t) < LINE_EVERY_MS);
                again |= steady;
                s.said = Some(Said {
                    line: self.number,
                    ms: 0,
                    times: 0,
                    steady,
                });
            }
        }
        let many = of.len();
        said.push(match of.first() {
            Some(id) if many == 1 => {
                let more = if again { ", once more" } else { "" };
                let line = "nothing of it is played, though its packets arrive";
                (*id, format!("{line}{more}"))
            }
            _ => {
                let more = if self.lines.is_empty() { "" } else { "more " };
                let line = "streams is played, though their packets arrive";
                (0, format!("nothing of {many} {more}{line}: {}", name(&of)))
            }
        });
        self.lines.insert(
            self.number,
            Line {
                many,
                left: of.clone(),
                of,
                longest_ms: 0,
                stopped: false,
                back_ms: None,
                told_ms: None,
            },
        );
        said
    }
}

impl Stream {
    fn end_silence(&mut self, end_ms: u64) -> Option<Period> {
        let silent = self.silent.take()?;
        self.longest_ms = self.longest_ms.max(silent.kept_ms(end_ms));
        let ms = end_ms.saturating_sub(silent.since_ms);
        if let Some(said) = self.said.as_mut() {
            said.ms += ms;
            said.times += 1;
        }
        Some(Period {
            since_ms: silent.since_ms,
            ms,
            arriving: silent.arriving,
            first: silent.first,
            said: self.said.is_some(),
        })
    }

    /// It is time to say it, or will be in `early_ms`.
    fn is_due(&self, now_ms: u64, early_ms: u64, card_ms: u64) -> bool {
        self.said.is_none() && self.is_silent(now_ms, early_ms, card_ms)
    }

    /// Nothing of it is played though its packets arrive, for long enough to be said, or will
    /// have been in `early_ms`; the sound card was made at `card_ms`.
    fn is_silent(&self, now_ms: u64, early_ms: u64, card_ms: u64) -> bool {
        let Some(silent) = self.silent.filter(|_| self.receiving) else {
            return false;
        };
        let least = if silent.first { FIRST_MS } else { UNPLAYED_MS };
        let lately = |at: u64| now_ms.saturating_sub(at) < LATELY_MS;
        let from_ms = silent.since_ms.max(self.coming_ms).max(card_ms);
        now_ms.saturating_sub(from_ms) + early_ms >= least && self.packet_ms.is_some_and(lately)
    }
}

impl Line {
    /// Says what there is to say of a line of several: which are played again, and its end.
    /// Whether it goes on.
    fn tell(
        &mut self,
        now_ms: u64,
        name: &dyn Fn(&BTreeSet<u32>) -> String,
        said: &mut Vec<(u32, String)>,
    ) -> bool {
        if self.many == 1 {
            // Its end is said by the stream; one that was removed has its own last words.
            return !self.of.is_empty();
        }
        let how = match self.stopped {
            false => "played again",
            true => "played again, or received no more",
        };
        let ms = length(self.longest_ms);
        if self.of.is_empty() {
            let which = match (self.many, self.left.len()) {
                (many, left) if many == left => format!("all {many} streams are"),
                (many, 1) => format!("the last of {many} streams is"),
                (many, left) => format!("the last {left} of {many} streams are"),
            };
            let line = format!("{which} {how}, after {ms}: {}", name(&self.left));
            said.push((0, line));
            return false;
        }
        let settled = |t: u64| now_ms.saturating_sub(t) >= TOGETHER_MS;
        let settled = self.back_ms.is_some_and(settled);
        let due = self
            .told_ms
            .is_none_or(|t| now_ms.saturating_sub(t) >= LINE_EVERY_MS);
        if settled && due {
            let (many, left) = (self.many, self.of.len());
            let back = many - left;
            self.left = self.of.clone();
            let are = |n: usize| if n == 1 { "is" } else { "are" };
            let which = name(&self.of);
            let (now, not) = (are(back), are(left));
            said.push((
                0,
                format!("{back} of {many} streams {now} {how}; {left} {not} not: {which}"),
            ));
            self.told_ms = Some(now_ms);
            self.back_ms = None;
        }
        true
    }
}

/// "Stage 1, Stage 2, Stage 3 and 5 more".
fn names(of: &BTreeSet<u32>, name: &dyn Fn(u32) -> String, most: usize) -> String {
    let named: Vec<String> = of.iter().take(most).map(|id| name(*id)).collect();
    let more = of.len().saturating_sub(most);
    let more = if more > 0 {
        format!(" and {more} more")
    } else {
        String::new()
    };
    format!("{}{more}", named.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASS: u64 = 50;

    /// Numbers that look random, the same each time (xorshift).
    struct Dice(u64);
    impl Dice {
        fn roll(&mut self, below: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % below
        }
    }

    /// What a person who reads the lines knows of one stream, worked out from what it does alone.
    #[derive(Clone, Default)]
    struct Model {
        silent_since: Option<u64>,
        played_since: u64,
        heard: bool,
    }

    /// A person who reads the lines, which name every stream here: which of them they leave
    /// silent, by line.
    #[derive(Default)]
    struct Reader(Vec<BTreeSet<u32>>);

    impl Reader {
        fn read(&mut self, id: u32, l: &str) {
            let named = || -> BTreeSet<u32> {
                let (_, names) = l.rsplit_once(": ").expect("it names them");
                let of = |n: &str| n.strip_prefix("Stage ").unwrap().parse().unwrap();
                names.split(", ").map(of).collect()
            };
            if l.starts_with("nothing of it is played") {
                self.0.push([id].into());
            } else if l.starts_with("played again") || l.starts_with("it stopped receiving") {
                self.end(&[id].into(), l);
            } else if l.starts_with("nothing of ") {
                self.0.push(named());
            } else if l.contains(" not: ") {
                let left = named();
                let all = self.0.iter().enumerate();
                // One that fell silent again before its old line said that it was back is in both:
                // the newest that has them all is the one they are in.
                let of = all.rev().find(|(_, o)| o.is_superset(&left));
                let at = of.map(|(at, _)| at);
                let at = at.unwrap_or_else(|| panic!("no such line: {l}, open {:?}", self.0));
                self.0[at] = left;
            } else {
                self.end(&named(), l);
            }
        }

        fn end(&mut self, of: &BTreeSet<u32>, l: &str) {
            let at = self.0.iter().position(|o| o == of);
            self.0
                .remove(at.unwrap_or_else(|| panic!("no such line: {l}, open {:?}", self.0)));
        }

        fn silent(&self) -> BTreeSet<u32> {
            self.0.iter().flatten().copied().collect()
        }
    }

    #[test]
    fn each_silent_stream_is_in_a_line_that_has_not_ended_whatever_the_others_do() {
        let name = |id: u32| format!("Stage {id}");
        for seed in crate::seeds::seeds(1, 400) {
            println!("seed {seed}"); // the last one shown is the one that fails
            let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let n = 1 + dice.roll(9) as u32;
            let mut u = Unplayed {
                named: 100,
                ..Unplayed::default()
            };
            let mut reader = Reader::default();
            let mut model = vec![Model::default(); n as usize + 1];
            let mut until = vec![0u64; n as usize + 1];
            let mut plays = vec![true; n as usize + 1];
            let mut said: Vec<(u32, String)> = Vec::new();
            let mut read = 0;
            // Some storms are of the whole card, some of single streams, fast or slow.
            let slow = [1_500, 4_000, 20_000][dice.roll(3) as usize];
            (1..=n).for_each(|id| u.begin(id));
            let mut card_until = 0;
            for now in (PASS..=120_000).step_by(PASS as usize) {
                if now > card_until && dice.roll(600) == 0 {
                    card_until = now + dice.roll(8_000);
                }
                for id in 1..=n {
                    let i = id as usize;
                    if now > until[i] {
                        plays[i] = dice.roll(2) == 0;
                        until[i] = now + dice.roll(slow);
                    }
                    let played = plays[i] && now > card_until;
                    let last = now - PASS;
                    let m = &mut model[i];
                    if played {
                        if m.silent_since.take().is_some() || !m.heard {
                            m.played_since = last;
                        }
                        m.heard = true;
                    } else {
                        m.silent_since.get_or_insert(last);
                    }
                    said.extend(u.pass(id, (last, now), true, played).1.map(|l| (id, l)));
                }
                said.extend(u.tick(now, &name));
                for (id, l) in &said[read..] {
                    reader.read(*id, l);
                }
                read = said.len();
                // What the lines say: every one that is silent, and at most for a moment one
                // that is just back.
                let open = reader.silent();
                assert!(
                    open.is_superset(&u.open()),
                    "seed {seed} at {now}: {said:#?}"
                );
                for id in 1..=n {
                    let m = &model[id as usize];
                    let least = if m.heard { UNPLAYED_MS } else { FIRST_MS };
                    if m.silent_since.is_some_and(|s| now - s >= least) {
                        assert!(open.contains(&id), "seed {seed}: {id} at {now}: {said:#?}");
                    }
                    let played_ms = now - m.played_since;
                    let rested = m.silent_since.is_none() && played_ms > 2 * LINE_EVERY_MS + 1_000;
                    assert!(
                        !(rested && open.contains(&id)),
                        "seed {seed}: {id} at {now} is played"
                    );
                }
            }
            // Everything is played again: each line ends, and the lines add up.
            for now in (120_050..=145_000).step_by(PASS as usize) {
                for id in 1..=n {
                    said.extend(u.pass(id, (now - PASS, now), true, true).1.map(|l| (id, l)));
                }
                said.extend(u.tick(now, &name));
            }
            assert!(
                u.open().is_empty() && u.lines.is_empty(),
                "seed {seed}: {u:?}"
            );
            for (id, l) in &said[read..] {
                reader.read(*id, l);
            }
            assert!(reader.silent().is_empty(), "seed {seed}: {said:#?}");
            // However it comes and goes: a few lines a stream in 10 s at most.
            let most = n as usize * 4 * 145 / 10;
            assert!(
                said.len() <= most,
                "seed {seed}: {} lines of {n} streams",
                said.len()
            );
        }
    }

    /// Streams 1 to `n` for `until_ms`; `silent` says which when.
    fn run(n: u32, until_ms: u64, silent: impl Fn(u32, u64) -> bool) -> Vec<(u64, u32, String)> {
        let mut u = Unplayed::default();
        (1..=n).for_each(|id| u.begin(id));
        let mut said = Vec::new();
        for now in (PASS..=until_ms).step_by(PASS as usize) {
            for id in 1..=n {
                let line = u.pass(id, (now - PASS, now), true, !silent(id, now)).1;
                said.extend(line.map(|l| (now, id, l)));
            }
            let lines = u.tick(now, &|id| format!("Stage {id}"));
            said.extend(lines.into_iter().map(|(id, l)| (now, id, l)));
        }
        said
    }

    fn lines(said: &[(u64, u32, String)]) -> Vec<(u32, &str)> {
        said.iter().map(|(_, id, l)| (*id, l.as_str())).collect()
    }

    #[test]
    fn a_line_of_several_says_which_are_back_and_which_are_not() {
        // Five at 5 s; three are back at 10 s, one more at 30 s, the last at 50 s. Two others at 20 s.
        let said = run(7, 60_000, |id, now| match id {
            1..=3 => now > 5_000 && now <= 10_000,
            4 => now > 5_000 && now <= 30_000,
            5 => now > 5_000 && now <= 50_000,
            _ => now > 20_000 && now <= 25_000,
        });
        assert_eq!(
            lines(&said),
            [
                (0, "nothing of 5 streams is played, though their packets arrive: Stage 1, Stage 2, Stage 3 and 2 more"),
                (0, "3 of 5 streams are played again; 2 are not: Stage 4, Stage 5"),
                (0, "nothing of 2 more streams is played, though their packets arrive: Stage 6, Stage 7"),
                (0, "all 2 streams are played again, after 5.00 s: Stage 6, Stage 7"),
                (0, "4 of 5 streams are played again; 1 is not: Stage 5"),
                (0, "the last of 5 streams is played again, after 45.00 s: Stage 5"),
            ]
        );
    }

    /// Stage 4 is back, which its line has not said yet, and falls silent again with Stage 2.
    #[test]
    fn one_silent_again_before_its_line_said_that_it_was_back_is_in_the_newer_line() {
        let said = run(4, 40_000, |id, now| match id {
            1 => now > 5_000 && now <= 8_000,
            2 => now > 10_000 && now <= 13_000,
            3 => now > 5_000 && now <= 30_000,
            _ => now > 5_000 && now <= 30_000 && !(now > 9_000 && now <= 10_000),
        });
        assert_eq!(
            lines(&said)[..4],
            [
                (0, "nothing of 3 streams is played, though their packets arrive: Stage 1, Stage 3, Stage 4"),
                (0, "1 of 3 streams is played again; 2 are not: Stage 3, Stage 4"),
                (0, "nothing of 2 more streams is played, though their packets arrive: Stage 2, Stage 4"),
                (0, "1 of 2 streams is played again; 1 is not: Stage 4"),
            ]
        );
        let mut reader = Reader::default();
        for (at, id, l) in &said {
            reader.read(*id, l);
            if *at > 7_500 && *at < 30_000 {
                assert!(reader.silent().is_superset(&[3, 4].into()), "{at}: {l}");
            }
        }
        assert!(reader.silent().is_empty(), "{said:#?}");
    }

    #[test]
    fn one_that_comes_and_goes_is_said_and_ends_once_it_stays() {
        // 3 s silent, 2 s played, for a minute; then played.
        let said = run(1, 90_000, |_, now| {
            now > 5_000 && now <= 65_000 && (now - 1) % 5_000 < 3_000
        });
        assert_eq!(
            lines(&said),
            [
                (1, "nothing of it is played, though its packets arrive"),
                (1, "played again, after 3.00 s"),
                (
                    1,
                    "nothing of it is played, though its packets arrive, once more"
                ),
                (1, "played again, after 33.00 s in 11 times"),
            ]
        );
    }
}
