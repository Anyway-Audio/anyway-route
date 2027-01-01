// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Whether the audio threads go round: the sound card's, while something is received, and that
//! of each send. The watchdog looks once a second, on its own thread, so that it sees one that
//! stands still also while the engine's pass waits for it.
//!
//! **It only says so**, in the history: a line once a thread has stood still for [`STILL_MS`],
//! and another when it goes round again. The program is ended for it only when asked to
//! (`--watchdog-sound`, see [`crate::sound_ends`]).
//!
//! Each thread counts the blocks it comes to ([`Levels::blocks`]); a count that does not move is a
//! thread that does not. An open send always has a packet to send, each millisecond or few, so
//! none may stand still: one that has to wait, for a clock or a network, is closed. One that hangs
//! is closed by the engine too, after 1 s, and its thread left behind; it is seen here only when
//! the engine itself waits for it. A computer
//! that slept, or was too busy to run the watchdog itself, is no thread's fault: of the time
//! between two looks no more counts than there should have been.
//!
//! [`Levels::blocks`]: anyway_route::levels::Levels::blocks

use std::collections::BTreeMap;
use std::time::Duration;

/// A thread that has stood still for this long is said to.
pub const STILL_MS: u64 = 2_000;

/// An audio thread: a send's, by its number, or the sound card's (None).
pub type Thread = Option<u32>;

#[derive(Debug)]
struct Seen {
    blocks: u64,
    still_ms: u64,
    said: bool,
    /// It was seen to go on, at least once.
    moved: bool,
}

/// What to say of a thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// It has stood still for [`STILL_MS`].
    Still(Thread),
    /// It goes round again, after about so many milliseconds.
    Again(Thread, u64),
    /// The engine closed it while it stood still, after about so many milliseconds.
    Closed(Thread, u64),
}

#[derive(Debug, Default)]
pub struct SoundWatch {
    seen: BTreeMap<Thread, Seen>,
    last_ms: Option<u64>,
}

impl SoundWatch {
    /// A look at `now_ms`, `every` after the last if all is well: the threads there are, each
    /// with the blocks it has come to.
    pub fn look(&mut self, now_ms: u64, every: Duration, threads: &[(Thread, u64)]) -> Vec<Event> {
        let every_ms = every.as_millis() as u64;
        let since = self.last_ms.map_or(0, |l| now_ms.saturating_sub(l));
        let counts_ms = since.min(every_ms);
        self.last_ms = Some(now_ms);
        let mut events = Vec::new();
        // One that is gone was closed or stopped by the engine.
        self.seen.retain(|id, s| {
            let there = threads.iter().any(|(t, _)| t == id);
            if !there && s.said {
                events.push(Event::Closed(*id, s.still_ms));
            }
            there
        });
        for (id, blocks) in threads {
            let new = Seen {
                blocks: *blocks,
                still_ms: 0,
                said: false,
                moved: false,
            };
            let Some(s) = self.seen.get_mut(id) else {
                self.seen.insert(*id, new);
                continue;
            };
            if s.blocks != *blocks {
                if s.said {
                    events.push(Event::Again(*id, s.still_ms));
                }
                *s = Seen { moved: true, ..new };
                continue;
            }
            s.still_ms += counts_ms;
            if !s.said && s.still_ms >= STILL_MS {
                s.said = true;
                events.push(Event::Still(*id));
            }
        }
        events
    }

    /// The thread that has stood still for longest, and for how long; None while all go round.
    pub fn stillest(&self) -> Option<(Thread, u64)> {
        let still = self.seen.iter().filter(|(_, s)| s.still_ms > 0);
        still
            .map(|(t, s)| (*t, s.still_ms))
            .max_by_key(|(_, ms)| *ms)
    }

    /// Whether the sound card's thread is there and goes round.
    pub fn card_goes_round(&self) -> bool {
        self.seen.get(&None).is_some_and(|s| s.still_ms == 0)
    }

    /// For the engine's checks: whether the sound card's thread goes round (true) or stands still;
    /// None where there is none, or nobody has seen it move yet.
    pub fn card(&self) -> Option<bool> {
        let s = self.seen.get(&None)?;
        match s.still_ms {
            0 => s.moved.then_some(true),
            ms => (ms >= STILL_MS).then_some(false),
        }
    }

    /// Between two engines there is nothing to watch.
    pub fn forget(&mut self) {
        *self = SoundWatch::default();
    }
}

impl Event {
    /// The history line, and the send it is about (0: the engine).
    pub fn line(self) -> (u32, String) {
        let secs = |ms: u64| (ms + 500) / 1_000;
        let still = STILL_MS / 1_000;
        match self {
            Event::Still(Some(id)) => (
                id,
                format!(
                    "it has stopped sending: nothing was sent for {still} s (its thread stands still)"
                ),
            ),
            Event::Still(None) => (
                0,
                format!(
                    "the sound card has stopped taking sound: nothing was played for {still} s (its thread stands still)"
                ),
            ),
            Event::Again(Some(id), ms) => {
                (id, format!("it sends again, after about {} s", secs(ms)))
            }
            Event::Again(None, ms) => (
                0,
                format!("the sound card takes sound again, after about {} s", secs(ms)),
            ),
            Event::Closed(Some(id), ms) => (
                id,
                format!("it was closed while it sent nothing, after about {} s", secs(ms)),
            ),
            Event::Closed(None, ms) => (
                0,
                format!(
                    "the sound card took no sound until nothing was received any more, after about {} s",
                    secs(ms)
                ),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOK: Duration = Duration::from_secs(1);

    #[test]
    fn the_card_is_said_to_run_only_once_it_was_seen_to_move() {
        let mut w = SoundWatch::default();
        let mut at = |s: u64, threads: &[(Thread, u64)]| {
            w.look(s * 1_000, LOOK, threads);
            w.card()
        };
        assert_eq!(at(0, &[(Some(1), 5)]), None);
        assert_eq!(at(1, &[(None, 5)]), None);
        assert_eq!(at(2, &[(None, 6)]), Some(true));
        assert_eq!(at(3, &[(None, 6)]), None);
        assert_eq!(at(4, &[(None, 6)]), Some(false));
        assert_eq!(at(5, &[]), None);
    }

    /// Looks at these times (s); the card's thread and send 1 go round, but for send 1 in
    /// `still`.
    fn looks(at: &[u64], still: std::ops::Range<u64>) -> Vec<Event> {
        let mut w = SoundWatch::default();
        let mut events = Vec::new();
        let mut blocks = 0;
        for t in at {
            if !still.contains(t) {
                blocks += 1_000;
            }
            events.extend(w.look(t * 1_000, LOOK, &[(None, *t), (Some(1), blocks)]));
        }
        events
    }

    #[test]
    fn one_that_stands_still_is_said_once_and_when_it_goes_on() {
        let all: Vec<u64> = (1..=20).collect();
        assert_eq!(looks(&all, 0..0), []);
        assert_eq!(looks(&all, 5..6), [], "one look with no block is not still");
        assert_eq!(
            looks(&all, 5..12),
            [Event::Still(Some(1)), Event::Again(Some(1), 7_000)]
        );
    }

    #[test]
    fn a_computer_that_slept_or_was_held_up_is_no_threads_fault() {
        // Nothing ran from 5 s to 3 h later, the watchdog neither.
        assert_eq!(
            looks(&[1, 2, 3, 4, 5, 10_800, 10_801, 10_802], 10_800..10_801),
            []
        );
        // Looks that come late, each finding a block: a busy machine.
        assert_eq!(looks(&[1, 6, 12, 19, 25], 0..0), []);
        // One that is really still is found then too, a little later.
        let late: Vec<u64> = (0..10).map(|n| n * 5).collect();
        assert_eq!(looks(&late, 10..46), [Event::Still(Some(1))]);
    }

    #[test]
    fn one_closed_is_not_still_and_one_opened_again_begins_anew() {
        let mut w = SoundWatch::default();
        let mut look = |t: u64, threads: &[(Thread, u64)]| w.look(t * 1_000, LOOK, threads);
        look(1, &[(Some(1), 500)]);
        look(2, &[(Some(1), 500)]);
        // Closed while the engine waits for a clock, for as long as that takes.
        for t in 3..60 {
            assert_eq!(look(t, &[]), []);
        }
        // Closed while it stands still, and said to: its end is said too.
        look(60, &[(Some(2), 7)]);
        look(61, &[(Some(2), 7)]);
        assert_eq!(look(62, &[(Some(2), 7)]), [Event::Still(Some(2))]);
        assert_eq!(look(63, &[]), [Event::Closed(Some(2), 2_000)]);
        // Open again, on a count of its own.
        assert_eq!(look(64, &[(Some(1), 500)]), []);
        assert_eq!(look(65, &[(Some(1), 3)]), []);
    }
}
