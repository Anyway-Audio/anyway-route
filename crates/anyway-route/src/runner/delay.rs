// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The delay a person chose for a received stream, and whether it is long enough: each delay is a feed of
//! its own ([`super::play`]), so that a change is one block's fade between two feeds of the same audio.

use anyway_route_core::core::delay::{breaks_up, too_short};
use anyway_route_core::dropouts::Sample;
use anyway_route_core::resolve::Report;

use super::Held;

/// Audio that came too late in this many reports within this long is said.
const LATE_REPORTS: u32 = 3;
const LATE_WITHIN_NS: i64 = 10_000_000_000;
/// And again after this long, if it still does.
const AGAIN_NS: i64 = 600_000_000_000;
/// What is allowed beyond the latest audio seen, as Stream does.
const SPARE_MS: f64 = 5.0;

/// The delay chosen for a join, and what was seen of it.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Delay {
    /// In microseconds; None: automatic.
    pub us: Option<u32>,
    /// The reports in which audio came too late: since when, how many, and the most it needed (ms).
    late: Option<(i64, u32, f64)>,
    /// Gaps and packets lost, as last seen.
    gaps: u64,
    lost: u64,
    said_ns: Option<i64>,
    /// The delay it was last said to play at, longer than chosen (ms).
    said_plays: f64,
}

impl Delay {
    pub fn of(us: Option<u32>) -> Delay {
        Delay {
            us,
            ..Delay::default()
        }
    }
}

/// What a delay needs, of audio that was `margin_ms` ahead of what was needed at `offset_ms`.
fn needs(offset_ms: f64, margin_ms: f64) -> f64 {
    (offset_ms - margin_ms + SPARE_MS).ceil()
}

/// What is to be said of the delay chosen for `held`, after its report: that it plays at a longer one, or
/// that some of the audio comes too late for it.
pub(super) fn mind(
    held: &mut Held,
    report: &Report,
    sample: &Sample,
    now_ns: i64,
) -> Option<String> {
    let mut delay = held.delay;
    let chosen_ms = f64::from(delay.us?) / 1000.0;
    let (gaps, lost) = (report.counters[2], sample.lost);
    let gapped = gaps > std::mem::replace(&mut delay.gaps, gaps);
    let lost = lost != std::mem::replace(&mut delay.lost, lost);
    let heard = held.plays.values().find_map(|p| p.heard());
    let heard = heard.filter(|f| f.source.chosen == delay.us);
    let mut said = None;
    if let Some((plays_ms, _)) = heard.and_then(|f| f.stats.offset()) {
        let comes = report.packet_age_ms.is_some_and(|a| a <= 100);
        let late = sample.margin_ms.filter(|m| *m < 0.0);
        // Not what a lost packet leaves, nor a stream that stops.
        if let (Some(margin), true, true, false) = (late, comes, gapped, lost) {
            let need = needs(plays_ms, margin);
            let seen = delay
                .late
                .filter(|l| now_ns.saturating_sub(l.0) <= LATE_WITHIN_NS);
            let (since, times, most) = seen.unwrap_or((now_ns, 0, need));
            delay.late = Some((since, times + 1, most.max(need)));
            let again = |t: i64| now_ns.saturating_sub(t) >= AGAIN_NS;
            if times + 1 >= LATE_REPORTS && delay.said_ns.is_none_or(again) {
                delay.said_ns = Some(now_ns);
                said = Some(breaks_up(plays_ms, most.max(need)));
            }
        }
        if said.is_none() && plays_ms > chosen_ms.max(delay.said_plays) + 0.5 {
            delay.said_plays = plays_ms;
            said = Some(too_short(chosen_ms, plays_ms));
        }
    }
    held.delay = delay;
    said
}
