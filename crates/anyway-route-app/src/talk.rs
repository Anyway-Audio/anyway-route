// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Whether a device that is connected answers. A connection that stands says little: a device's
//! AES70 side may send its keep-alives while what is behind it stands still, and what the app
//! shows of it is then old. So:
//!
//! - **Not answering** is a device that has left a question without an answer for [`SILENT_AFTER`],
//!   until its next answer: that long for itself, beside the time the way takes, which the
//!   shortest of its last few answers tells (one that came late is the device's own doing). A
//!   large answer that is coming in is one; an answer that trickles is not.
//! - **Nor does one keep up** whose answers come one by one, but so late that a read of what
//!   changed takes longer than [`PICTURE_MOST`].
//! - **One that does so again** within [`STEADY_AFTER`] answers only now and then, and is said to,
//!   until it has kept up for that long: what is shown does not go back and forth. When it then
//!   leaves a question for [`FOR_GOOD`] longer, it is not answering again.
//! - **It is asked something** every [`ASK_EVERY`] when nothing else was. A keep-alive is due when
//!   nothing has been sent for ten seconds on the phone: the question goes just before, and in
//!   its place, so that a phone's radio is not woken once more for it.
//!
//! Pure: it is given the time.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub(crate) const SILENT_AFTER: Duration = Duration::from_secs(3);
/// A whole read of a device far away (1.2 s there and back) takes about 17 s.
pub(crate) const PICTURE_MOST: Duration = Duration::from_secs(30);
pub(crate) const STEADY_AFTER: Duration = Duration::from_secs(60);
pub(crate) const FOR_GOOD: Duration = Duration::from_secs(10);
/// So many answers tell how long the way takes.
const WAY_OF: usize = 5;
/// Just under the phone's keep-alive ([`crate::control::KEEP_ALIVE_MS`]).
pub(crate) const ASK_EVERY: Duration = Duration::from_millis(9_800);

/// What is shown of a device is old.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Old {
    /// When it was good last, to some seconds, by the steady clock ([`crate::awake::steady_ms`]):
    /// the computer's own may be set meanwhile.
    pub good: u64,
    /// The device does answer, now and then.
    pub now_and_then: bool,
}

impl Old {
    /// Of when it is, in seconds since 1970, where the steady clock says `steady` ms now and the
    /// computer's `wall` s. None when that cannot be told.
    pub fn at(&self, steady: u64, wall: u64) -> Option<u64> {
        wall.checked_sub(steady.checked_sub(self.good)? / 1000)
    }
}

/// The questions to one device on one connection, and its answers.
#[derive(Debug)]
pub(crate) struct Talk {
    /// Questions under way.
    waits: usize,
    /// Since when one has had no answer.
    since: Option<Instant>,
    /// When something was asked last.
    last: Instant,
    /// How long each of the last answers took that did not come late, the newest last.
    ways: VecDeque<Duration>,
    /// When a large answer was seen coming in last.
    coming: Option<Instant>,
    /// Since when what changed is being read.
    reading: Option<Instant>,
    /// When what is shown was good last, by the steady clock, in ms.
    good: u64,
    /// Not answering, or not keeping up.
    marked: bool,
    /// Since when it is so now; None: it answers.
    began: Option<Instant>,
    /// It was so until then.
    over: Option<Instant>,
    now_and_then: bool,
    /// To be asked at once: the app is on show again.
    wanted: bool,
}

impl Talk {
    pub(crate) fn new(now: Instant, steady: u64) -> Talk {
        Talk {
            waits: 0,
            since: None,
            last: now,
            ways: VecDeque::new(),
            coming: None,
            reading: None,
            good: steady,
            marked: false,
            began: None,
            over: None,
            now_and_then: false,
            wanted: false,
        }
    }

    pub(crate) fn asked(&mut self, now: Instant) {
        self.waits += 1;
        (self.last, self.wanted) = (now, false);
        self.since.get_or_insert(now);
    }

    /// One question less: it was answered, `took` after it was asked.
    pub(crate) fn answered(&mut self, now: Instant, steady: u64, took: Duration) {
        // How it was until now, before this changes it.
        self.look(now);
        self.waits = self.waits.saturating_sub(1);
        if took < SILENT_AFTER {
            self.ways.push_back(took);
            if self.ways.len() > WAY_OF {
                self.ways.pop_front();
            }
        }
        self.since = (self.waits > 0).then_some(now);
        if self.reading.is_none() {
            self.good = steady;
        }
    }

    /// One question less: nobody waits for its answer any more.
    pub(crate) fn given_up(&mut self, now: Instant) {
        self.waits = self.waits.saturating_sub(1);
        // Given up early, it says nothing of the device.
        let early = |since: Instant| now < since + self.patience();
        if self.waits == 0 && self.since.is_some_and(early) {
            self.since = None;
        }
    }

    /// How long an answer may be without the device being silent.
    pub(crate) fn patience(&self) -> Duration {
        SILENT_AFTER + self.ways.iter().min().copied().unwrap_or_default()
    }

    pub(crate) fn coming_in(&mut self, now: Instant) {
        self.coming = Some(now);
    }

    /// When what is shown was good last, by the steady clock, in ms.
    #[cfg(feature = "listen")]
    pub(crate) fn good(&self) -> u64 {
        self.good
    }

    /// What changed is being read, from now on or already.
    pub(crate) fn reads(&mut self, now: Instant) {
        self.reading.get_or_insert(now);
    }

    /// It is read.
    pub(crate) fn has_read(&mut self, now: Instant, steady: u64) {
        self.look(now);
        (self.reading, self.good) = (None, steady);
    }

    pub(crate) fn wants(&mut self) {
        self.wanted = true;
    }

    /// From when on it counts as silent, and from when on as not keeping up.
    fn due(&self) -> [Option<Instant>; 2] {
        let silent = self
            .since
            .map(|s| self.coming.map_or(s, |c| s.max(c)) + self.patience());
        [silent, self.reading.map(|r| r + PICTURE_MOST)]
    }

    /// Whether what is shown is old at `now`, and when to look again though nothing happens.
    pub(crate) fn look(&mut self, now: Instant) -> (Option<Old>, Option<Instant>) {
        let due = self.due();
        if due.iter().flatten().any(|at| now >= *at) {
            if !self.marked {
                let again = |over: Instant| now < over + STEADY_AFTER;
                (self.marked, self.now_and_then) = (true, self.over.is_some_and(again));
            }
            self.over = Some(now);
            self.began.get_or_insert(now);
        } else if self.marked {
            self.began = None;
            let steady = |over: Instant| now >= over + STEADY_AFTER;
            if !self.now_and_then || self.over.is_none_or(steady) {
                (self.marked, self.now_and_then) = (false, false);
            }
        }
        let for_good = self.began.filter(|_| self.now_and_then);
        let for_good = for_good.map(|began| began + FOR_GOOD);
        let old = self.marked.then_some(Old {
            good: self.good - self.good % 5_000,
            now_and_then: self.now_and_then && for_good.is_none_or(|at| now < at),
        });
        let steady = self.over.filter(|_| self.now_and_then);
        let steady = steady.map(|over| over + STEADY_AFTER);
        let next = due.into_iter().chain([steady, for_good]).flatten();
        (old, next.filter(|at| *at > now).min())
    }

    /// When to ask it something, if nothing else is asked by then; None while a question waits.
    pub(crate) fn ask_at(&self, now: Instant) -> Option<Instant> {
        if self.waits > 0 {
            return None;
        }
        match self.wanted {
            true => Some(now),
            false => Some((self.last + ASK_EVERY).max(now)),
        }
    }
}

/// The most pictures an engine gave by itself kept of one write.
const GIVEN_MOST: usize = 16;

/// What an engine says of its endpoints by itself, in the order it came between its answers: a
/// write learns from it whether somebody else changed them between its read and its change.
#[derive(Debug, Default)]
pub(crate) struct Given {
    /// Kept only while a write is under way.
    writes: usize,
    lists: VecDeque<Vec<u8>>,
    /// How many came in all, and how many of them before the last answer.
    came: usize,
    before_answer: usize,
    /// The number of the write's first change, and how many came before its answer.
    change: Option<u32>,
    before_change: Option<usize>,
}

impl Given {
    pub(crate) fn list(&mut self, list: &[u8]) {
        if self.writes == 0 {
            return;
        }
        self.came += 1;
        self.lists.push_back(list.to_vec());
        while self.lists.len() > GIVEN_MOST {
            self.lists.pop_front();
        }
    }

    /// A write begins.
    pub(crate) fn write(&mut self) {
        self.writes += 1;
        (self.change, self.before_change) = (None, None);
    }

    /// A change goes out by the number `n`.
    pub(crate) fn change(&mut self, n: u32) {
        if self.writes > 0 {
            self.change.get_or_insert(n);
        }
    }

    /// The answer to number `n` came.
    pub(crate) fn answer(&mut self, n: u32) {
        self.before_answer = self.came;
        if self.change == Some(n) {
            self.before_change.get_or_insert(self.came);
        }
    }

    /// Up to where they came before the last answer.
    pub(crate) fn mark(&self) -> usize {
        self.before_answer
    }

    /// Those that came after `from` and before the answer to the write's first change.
    pub(crate) fn since(&self, from: usize) -> Vec<Vec<u8>> {
        let first = self.came - self.lists.len();
        let kept = (first..self.before_change.unwrap_or(0)).filter(|n| *n >= from);
        kept.filter_map(|n| self.lists.get(n - first).cloned())
            .collect()
    }

    pub(crate) fn done(&mut self) {
        self.writes = self.writes.saturating_sub(1);
        if self.writes == 0 {
            self.lists.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Duration = Duration::from_secs(1);

    /// A talk, and the seconds since its start: the steady clock says them too.
    struct Run {
        talk: Talk,
        born: Instant,
    }

    impl Run {
        fn new() -> Run {
            let born = Instant::now();
            Run {
                talk: Talk::new(born, 0),
                born,
            }
        }

        fn at(&self, s: f64) -> Instant {
            self.born + S.mul_f64(s)
        }

        fn asked(&mut self, s: f64) {
            let at = self.at(s);
            self.talk.asked(at);
        }

        fn answered(&mut self, s: f64) {
            self.answered_after(s, 0.0);
        }

        fn answered_after(&mut self, s: f64, took: f64) {
            let at = self.at(s);
            self.talk
                .answered(at, (s * 1_000.0) as u64, S.mul_f64(took));
        }

        fn old(&mut self, s: f64) -> Option<Old> {
            let at = self.at(s);
            self.talk.look(at).0
        }
    }

    fn since(s: u64) -> Option<Old> {
        let (good, now_and_then) = (s * 1_000, false);
        Some(Old { good, now_and_then })
    }

    #[test]
    fn one_that_leaves_a_question_is_old_from_the_third_second_until_its_next_answer() {
        let mut r = Run::new();
        r.asked(125.0);
        r.answered(125.1);
        r.asked(200.0);
        assert_eq!(r.old(202.9), None);
        let at = r.at(202.9);
        assert_eq!(r.talk.look(at).1, Some(r.at(203.0)), "looked at again then");
        assert_eq!(r.old(203.0), since(125));
        // The question is given up, and asked again: old all the while.
        let at = r.at(210.0);
        r.talk.given_up(at);
        assert_eq!(r.old(215.0), since(125));
        r.asked(220.0);
        assert_eq!(r.old(220.1), since(125));
        r.answered(220.2);
        assert_eq!(r.old(220.2), None);
        assert_eq!(r.old(900.0), None);
    }

    #[test]
    fn the_way_there_and_back_comes_on_top() {
        let mut r = Run::new();
        r.asked(1.0);
        r.answered_after(3.0, 2.0);
        r.asked(10.0);
        assert_eq!(r.old(14.9), None);
        assert!(r.old(15.0).is_some());
        // One that came late says nothing of the way, nor does a slow one among others.
        r.answered_after(30.0, 20.0);
        assert_eq!(r.talk.patience(), 5 * S);
        r.asked(100.0);
        r.answered_after(100.1, 0.1);
        for s in [110.0, 120.0, 130.0, 140.0] {
            r.asked(s);
            r.answered_after(s + 2.9, 2.9);
        }
        assert_eq!(r.talk.patience(), S.mul_f64(3.1));
        // Until all of the last few are so.
        r.asked(150.0);
        r.answered_after(152.9, 2.9);
        assert_eq!(r.talk.patience(), S.mul_f64(5.9));
    }

    /// Every answer 5.5 s late, and nothing else asked: said each time, not once.
    #[test]
    fn one_whose_every_answer_is_late_is_said_so_all_along() {
        let mut r = Run::new();
        for round in 0..12 {
            let start = f64::from(round) * 10.0;
            r.asked(start);
            assert!(r.old(start + 3.0).is_some(), "{round}");
            r.answered_after(start + 5.5, 5.5);
            assert_eq!(r.old(start + 6.0).is_some(), round > 0, "{round}");
        }
    }

    /// Now and then, and then no more: it is not answering, and the next answer makes it now and
    /// then again.
    #[test]
    fn one_that_answered_now_and_then_and_stops_is_not_answering() {
        let mut r = Run::new();
        for start in [0.0, 10.0] {
            r.asked(start);
            assert!(r.old(start + 3.0).is_some());
            r.answered_after(start + 4.0, 4.0);
            r.old(start + 4.0);
        }
        r.asked(20.0);
        let now_and_then = |old: Option<Old>| old.unwrap().now_and_then;
        assert!(now_and_then(r.old(23.0)));
        let at = r.at(23.0);
        assert_eq!(r.talk.look(at).1, Some(r.at(33.0)));
        assert!(now_and_then(r.old(32.9)));
        assert!(!now_and_then(r.old(33.0)));
        assert!(!now_and_then(r.old(500.0)));
        r.answered_after(501.0, 481.0);
        assert!(now_and_then(r.old(501.0)));
        assert_eq!(r.old(561.0), None);
    }

    #[test]
    fn of_when_it_is_goes_by_the_time_since_whatever_the_clock_was_set_to() {
        let good = 600_000;
        let old = Old {
            good,
            now_and_then: false,
        };
        assert_eq!(old.at(good + 120_000, 1_000_000), Some(999_880));
        // Set back an hour meanwhile: two minutes ago all the same.
        assert_eq!(old.at(good + 120_000, 996_400), Some(996_280));
        // It cannot be told.
        assert_eq!(old.at(good - 1, 1_000_000), None);
        assert_eq!(old.at(good + 120_000, 60), None);
    }

    #[test]
    fn a_question_given_up_early_says_nothing() {
        let mut r = Run::new();
        r.asked(1.0);
        let at = r.at(2.0);
        r.talk.given_up(at);
        assert_eq!(r.old(60.0), None);
    }

    /// Several questions at once: one answered says that the device is there, and the others wait
    /// from then.
    #[test]
    fn an_answer_gives_the_others_their_time_anew() {
        let mut r = Run::new();
        r.asked(1.0);
        r.asked(1.0);
        r.answered(3.5);
        assert_eq!(r.old(6.4), None);
        assert!(r.old(6.5).is_some());
    }

    #[test]
    fn a_large_answer_that_is_coming_in_is_no_silence() {
        let mut r = Run::new();
        r.asked(1.0);
        for s in 2..12 {
            let at = r.at(f64::from(s));
            r.talk.coming_in(at);
            assert_eq!(r.old(f64::from(s) + 0.9), None);
        }
        assert!(r.old(14.0).is_some(), "it stopped coming");
    }

    /// Every answer within three seconds, and what changed is not read for half a minute.
    #[test]
    fn one_that_dribbles_its_answers_does_not_keep_up() {
        let mut r = Run::new();
        let at = r.at(61.0);
        r.talk.reads(at);
        let mut s = 61.0;
        while s < 90.0 {
            r.asked(s);
            assert_eq!(r.old(s + 2.8), None, "{s}");
            s += 2.9;
            r.answered(s);
        }
        // Of before the read began, though it answered since.
        assert_eq!(r.old(91.0), since(0));
        r.asked(s);
        r.answered(s + 2.9);
        assert_eq!(r.old(s + 2.9), since(0), "not by another late answer");
        let at = r.at(100.0);
        r.talk.has_read(at, 100_000);
        assert_eq!(r.old(100.0), None);
    }

    /// It stands still for 4 s in every 10, and is asked just then.
    #[test]
    fn one_that_hangs_again_and_again_does_not_go_back_and_forth() {
        let mut r = Run::new();
        let mut turns = Vec::new();
        let mut was = false;
        for round in 0..30 {
            let start = f64::from(round) * 10.0;
            r.asked(start);
            for tenth in 0..100 {
                let s = start + f64::from(tenth) / 10.0;
                if tenth == 40 {
                    r.answered_after(s, 4.0);
                }
                let old = r.old(s);
                if old.is_some() != was {
                    was = old.is_some();
                    turns.push((s, was));
                }
                if round > 0 && tenth > 30 {
                    assert!(old.unwrap().now_and_then);
                }
            }
        }
        // Once and back, then once more for good.
        assert_eq!(turns, [(3.0, true), (4.0, false), (13.0, true)]);
        // It was silent last until 294 s, and answers since.
        for s in 300..354 {
            r.asked(f64::from(s));
            r.answered(f64::from(s) + 0.1);
            assert!(r.old(f64::from(s) + 0.5).is_some(), "{s}");
        }
        assert_eq!(r.old(354.0), None);
    }

    #[test]
    fn it_is_asked_in_place_of_the_keep_alive_when_nothing_else_is() {
        assert!(ASK_EVERY.as_millis() < u128::from(crate::control::KEEP_ALIVE_MS));
        let mut r = Run::new();
        let ask = |r: &Run, s: f64| {
            let at = r.talk.ask_at(r.at(s))?;
            Some((at - r.born).as_secs_f64())
        };
        assert_eq!(ask(&r, 1.0), Some(9.8));
        r.asked(3.0);
        assert_eq!(ask(&r, 3.5), None, "one is under way");
        r.answered(4.0);
        assert_eq!(ask(&r, 4.1), Some(12.8), "from when something was asked");
        assert_eq!(ask(&r, 50.0), Some(50.0));
        r.talk.wants();
        assert_eq!(ask(&r, 5.0), Some(5.0));
    }

    #[test]
    fn what_came_between_two_answers_is_given() {
        let mut g = Given::default();
        g.list(b"no write");
        g.write();
        g.list(b"before");
        g.answer(1);
        let from = g.mark();
        g.change(3);
        g.list(b"between");
        g.answer(3);
        // The phone's own, and an answer to something else after it.
        g.list(b"after");
        g.answer(2);
        g.change(4);
        g.answer(4);
        assert_eq!(g.since(from), [b"between".to_vec()]);
        g.done();
        assert!(g.since(from).is_empty());
    }
}
