// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The delay a person chose for a received stream, kept in the patch, and what is said where it is too
//! short. The engine plays at it, or at the least that its sound output and the way of the audio take: Anyway
//! Stream raises it for both, and that is said. Audio that comes later now and then is silence, and said too.

use std::collections::BTreeMap;

use super::{Core, Refused};
use crate::event_log::RouteChange;

impl Core {
    /// The delays that were chosen, in microseconds, by subscription. The others are automatic.
    pub fn delays(&self) -> BTreeMap<u32, u32> {
        let all = self.patch.subscriptions.iter();
        all.filter_map(|s| s.delay_us.map(|us| (s.id, us)))
            .collect()
    }

    /// Chooses the delay of a subscription; None: automatic again. What plays goes on, and is heard at the
    /// new delay from one block to the next.
    pub fn set_delay(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        id: u32,
        us: Option<u32>,
    ) -> Result<(), Refused> {
        if self.patch.get(id).is_some_and(|s| s.delay_us == us) {
            return Ok(());
        }
        self.edit(now_ms, unix_ms, (id, RouteChange::DelaySet), false, |s| {
            s.delay_us = us
        })
    }
}

/// Milliseconds, with a tenth where there is one.
fn ms(ms: f64) -> String {
    let tenths = (ms * 10.0).round() / 10.0;
    format!("{tenths} ms")
}

/// The sound output, or the way of the audio, needs a longer delay than the one chosen.
pub fn too_short(chosen_ms: f64, plays_ms: f64) -> String {
    format!(
        "the chosen delay of {} is too short here: it plays at {}",
        ms(chosen_ms),
        ms(plays_ms)
    )
}

/// Some of the audio comes later than the chosen delay, and it breaks up.
pub fn breaks_up(plays_ms: f64, needs_ms: f64) -> String {
    format!(
        "the chosen delay is too short: some of the audio comes later than {} and is not heard; it needs {}, or \
         the automatic delay",
        ms(plays_ms),
        ms(needs_ms)
    )
}
