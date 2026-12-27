// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Whether the system gave a thread of ours real-time priority. The thread leaves the answer, and
//! does no more; an ordinary one says it.

use std::sync::atomic::{AtomicU8, Ordering};

use anyway_route_core::entry;
use anyway_route_core::line::Line;

/// The answer to one kind of thread.
pub struct Granted {
    /// 0: not asked. 1: refused. 2: granted. With [`TOLD`], said already.
    is: AtomicU8,
    who: &'static str,
}

const TOLD: u8 = 4;

pub static SEND: Granted = Granted::to("a send's thread");
pub static CARD: Granted = Granted::to("the sound card's thread");

impl Granted {
    const fn to(who: &'static str) -> Granted {
        Granted {
            is: AtomicU8::new(0),
            who,
        }
    }

    pub fn is(&self, granted: bool) {
        let is = 1 + u8::from(granted);
        if self.is.load(Ordering::Relaxed) & !TOLD != is {
            self.is.store(is, Ordering::Relaxed);
        }
    }

    /// The answer, once.
    fn line(&self) -> Option<Line> {
        let is = self.is.load(Ordering::Relaxed);
        if is == 0 || is & TOLD != 0 {
            return None;
        }
        // One that comes meanwhile is said next time.
        let told = self
            .is
            .compare_exchange(is, is | TOLD, Ordering::Relaxed, Ordering::Relaxed);
        told.ok()?;
        Some(match is {
            2 => entry!(Info, Sound, "real-time priority: granted to {}", self.who),
            _ => entry!(
                Warn,
                Sound,
                "real-time priority: refused to {}; the sound may break up when the computer is busy",
                self.who
            ),
        })
    }
}

/// What is new.
pub fn lines() -> impl Iterator<Item = Line> {
    [&SEND, &CARD].into_iter().filter_map(Granted::line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_answer_is_said_once() {
        let g = Granted::to("a thread");
        assert!(g.line().is_none());
        for (granted, word) in [(true, "granted"), (false, "refused")] {
            g.is(granted);
            assert!(g.line().unwrap().contains(word));
            g.is(granted);
            assert!(g.line().is_none());
        }
    }
}
