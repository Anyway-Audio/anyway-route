// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! How much an engine holds: the ordinary limits, or those of a small device
//! (`--profile small`), one switch for all of them.
//!
//! The limits bound what the engine's own data takes with everything at its
//! limit, a hostile network included: 256 MB ordinarily, 32 MB on a small
//! device. What is past a limit is refused with the number, and what was
//! there stays. A small device lists fewer of its neighbours; an ordinary
//! engine always lists 1,024.

use crate::network::{MAX_ENGINES, MAX_ENGINES_COUNTED};
use crate::patch::{MAX_SENDS, MAX_SUBSCRIPTIONS};
use crate::send_state::MAX_ANNOUNCED;

/// How much an engine holds. See the module's notes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Profile {
    /// A computer.
    #[default]
    Ordinary,
    /// A device with little memory.
    Small,
}

impl Profile {
    fn of<T>(self, ordinary: T, small: T) -> T {
        match self {
            Profile::Ordinary => ordinary,
            Profile::Small => small,
        }
    }

    /// Streams the patch takes.
    pub fn subscriptions(self) -> usize {
        self.of(MAX_SUBSCRIPTIONS, 8)
    }

    /// Streams the patch sends.
    pub fn sends(self) -> usize {
        self.of(MAX_SENDS, 4)
    }

    /// Announced streams held, to follow a name by and to draw.
    pub fn announced(self) -> usize {
        self.of(MAX_ANNOUNCED, 256)
    }

    /// Other devices listed.
    pub fn engines(self) -> usize {
        self.of(MAX_ENGINES, 128)
    }

    /// Other devices counted, so that it can be said how many are not listed.
    pub fn engines_counted(self) -> usize {
        self.of(MAX_ENGINES_COUNTED, 2 * 128)
    }

    /// Controllers' sessions at once, over TCP and WebSocket together.
    pub fn sessions(self) -> usize {
        self.of(16, 6)
    }

    /// What waits for one controller that reads slowly, in bytes; past it its session ends.
    pub fn session_queue_bytes(self) -> usize {
        self.of(1 << 20, 256 << 10)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ordinary limits are the ones the patch file's format allows; a small device has less
    /// of everything.
    #[test]
    fn a_small_device_holds_less_of_everything() {
        let of = |p: Profile| {
            [
                p.subscriptions(),
                p.sends(),
                p.announced(),
                p.engines(),
                p.engines_counted(),
                p.sessions(),
                p.session_queue_bytes(),
            ]
        };
        let (ordinary, small) = (of(Profile::default()), of(Profile::Small));
        assert_eq!(ordinary, [32, 16, 1024, 1024, 2048, 16, 1 << 20]);
        assert!(small.iter().zip(&ordinary).all(|(s, o)| s < o));
    }
}
