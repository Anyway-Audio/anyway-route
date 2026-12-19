// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The wait between tries to open a sound device that is not there: RETRY_MS at first, doubling
//! to a cap, so that a Pi with no sound card asks a few times a minute at most, and not every
//! 5 s for good. A device that is opened starts it over.

use anyway_route_core::resolve::RETRY_MS;

/// The longest wait between tries.
pub const BACKOFF_CAP_MS: u64 = 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Backoff {
    next_ms: u64,
}

impl Backoff {
    pub const fn new() -> Backoff {
        Backoff { next_ms: RETRY_MS }
    }

    /// The wait before the next try, which then lengthens (RETRY_MS, twice that, ... the cap).
    pub fn wait_ms(&mut self) -> u64 {
        let now = self.next_ms;
        self.next_ms = now.saturating_mul(2).min(BACKOFF_CAP_MS);
        now
    }

    /// The device opened: the next wait is the first again.
    pub fn reset(&mut self) {
        *self = Backoff::new();
    }
}

impl Default for Backoff {
    fn default() -> Self {
        Backoff::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wait_doubles_from_the_retry_to_the_cap_and_stays() {
        let mut b = Backoff::new();
        let waits: Vec<u64> = (0..7).map(|_| b.wait_ms()).collect();
        assert_eq!(
            waits,
            [5_000, 10_000, 20_000, 40_000, 60_000, 60_000, 60_000]
        );
    }

    #[test]
    fn a_reset_starts_the_waits_over() {
        let mut b = Backoff::new();
        for _ in 0..5 {
            b.wait_ms();
        }
        b.reset();
        assert_eq!(b.wait_ms(), RETRY_MS);
    }
}
