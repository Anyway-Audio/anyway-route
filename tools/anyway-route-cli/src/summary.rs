// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! How things stand, as entries of the log: the clock, and each route that is not well. A report
//! made after a crash, or with no engine running, has nothing else to tell it by.

use anyway_route::core::core::Core;
use anyway_route::core::line::{self, Built, Level, Line};
use anyway_route::core::network::ClockRole;
use anyway_route::core::resolve::Fine;
use anyway_route::core::send_state::SendFine;
use anyway_route::core::{entry, health::Health};
use anyway_route::log::report::SUMMARY;

/// The first, once the routes have had their time.
const FIRST_MS: u64 = 15_000;
const HOUR_MS: u64 = 3_600_000;
/// For an alert no sooner after the last than this.
const ALERT_MS: u64 = 600_000;
/// The most routes named in one.
const MOST: usize = 64;

/// When the next is due.
pub struct Due {
    at_ms: u64,
    last_ms: Option<u64>,
    /// The newest alert seen.
    alert: u64,
    /// One was raised since the last summary.
    raised: bool,
}

impl Due {
    pub fn new(now_ms: u64) -> Due {
        Due {
            at_ms: now_ms + FIRST_MS,
            last_ms: None,
            alert: 0,
            raised: false,
        }
    }

    pub fn is_now(&mut self, now_ms: u64, health: &Health) -> bool {
        let newest = health.alerts().iter().map(|a| a.seq).max().unwrap_or(0);
        self.raised |= newest > self.alert;
        self.alert = self.alert.max(newest);
        let again = self
            .last_ms
            .is_some_and(|t| now_ms.saturating_sub(t) >= ALERT_MS);
        let due = now_ms >= self.at_ms || (self.raised && again);
        if due {
            (self.last_ms, self.at_ms, self.raised) = (Some(now_ms), now_ms + HOUR_MS, false);
        }
        due
    }
}

/// The entries, each with the route it is about.
pub fn lines(core: &Core) -> Vec<(u32, Line)> {
    let clock = core.clock();
    let role = match clock.role {
        ClockRole::None => "no PTP clock runs",
        ClockRole::Leading => "leads",
        ClockRole::Following => "follows",
        ClockRole::Alone => "runs by itself",
        #[allow(unreachable_patterns)]
        _ => "another role",
    };
    let leader = clock
        .leader
        .as_deref()
        .map(|l| entry!(Info, Clock, ", leader {}", line::id(l)));
    let offset = clock
        .offset_ns
        .map(|ns| entry!(Info, Clock, ", offset {} us", ns / 1000));
    let patch = core.patch();
    let on = |all: usize, well: usize| Built(format!("{well} of {all}"));
    let subs: Vec<_> = patch.subscriptions.iter().filter(|s| s.enabled).collect();
    let sends: Vec<_> = patch.sends.iter().filter(|s| s.enabled).collect();
    let hears = |id| core.state(id).map(|s| s.fine) == Some(Fine::Receiving);
    let goes = |id| core.send_state(id).map(|s| s.fine) == Some(SendFine::Sending);
    let mut lines = vec![(
        0,
        entry!(
            Info,
            Engine,
            "{}clock: {}{}{}{}; {} subscriptions receive, {} sends are sent, {} alerts",
            SUMMARY,
            role,
            if clock.locked { ", locked" } else { "" },
            leader,
            offset,
            on(subs.len(), subs.iter().filter(|s| hears(s.id)).count()),
            on(sends.len(), sends.iter().filter(|s| goes(s.id)).count()),
            core.health().alerts().len()
        ),
    )];
    let bad = subs.iter().filter(|s| !hears(s.id)).map(|s| {
        let fine = core.state(s.id).map(|s| format!("{:?}", s.fine));
        (s.id, "subscription", &s.name, fine)
    });
    let unsent = sends.iter().filter(|s| !goes(s.id)).map(|s| {
        let fine = core.send_state(s.id).map(|s| format!("{:?}", s.fine));
        (s.id, "send", &s.name, fine)
    });
    lines.extend(bad.chain(unsent).take(MOST).map(|(id, kind, name, fine)| {
        let alerts = core.health().alerts().iter().filter(|a| a.endpoint == id);
        let why: Vec<Line> = alerts.map(|a| a.line("; ")).collect();
        let fine = Built(fine.unwrap_or_default().to_lowercase());
        let why = line::joined(&why, "");
        let line = entry!(
            Info,
            Stream,
            "{}{} {}: {}{}",
            SUMMARY,
            kind,
            line::name(name),
            fine,
            why
        );
        (id, line.at(Level::Warn))
    }));
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyway_route::core::health::AlertKind;

    #[test]
    fn it_is_due_after_the_start_each_hour_and_soon_after_an_alert() {
        let mut health = Health::new();
        let mut due = Due::new(0);
        assert!(!due.is_now(FIRST_MS - 1, &health));
        assert!(due.is_now(FIRST_MS, &health));
        assert!(!due.is_now(FIRST_MS + 1, &health));
        health.hold(AlertKind::PatchNotSaved, true, 1, "why".into());
        // Not again within ten minutes; then for the alert, once.
        assert!(!due.is_now(FIRST_MS + 2, &health));
        assert!(due.is_now(FIRST_MS + ALERT_MS, &health));
        assert!(!due.is_now(FIRST_MS + 2 * ALERT_MS, &health));
        assert!(due.is_now(FIRST_MS + ALERT_MS + HOUR_MS, &health));
    }
}
