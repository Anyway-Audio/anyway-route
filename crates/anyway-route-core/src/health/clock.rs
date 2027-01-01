// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The clock's health: its points, its events, what PTP is heard, and the alerts of them.

use super::*;
use crate::words::DETAILS_MAX;

/// One point of the clock's history.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClockPoint {
    /// When it was taken on the engine's monotonic clock, which the summaries' windows are
    /// measured on (a step of the wall clock does not stretch or shrink them).
    pub at_ms: u64,
    /// When it was taken, in milliseconds since 1970 (for people, and GetClockHistory).
    pub unix_ms: u64,
    pub role: ClockRole,
    pub locked: bool,
    pub offset_ns: Option<i64>,
    pub path_delay_ns: Option<i64>,
    pub jitter_ns: Option<i64>,
    /// The leader's clock identity.
    pub leader: Option<[u8; 8]>,
}

/// What the engine's PTP clock (Anyway Stream) told of, that the alerts say.
#[derive(Clone, Debug, PartialEq)]
pub enum ClockEvent {
    /// Another host sends in the name of the leader followed (`leader`, its port identity
    /// `<clock identity>/<port>`).
    Contested { leader: String },
    /// The time given stepped by `by_ns` while the leader stayed `leader`.
    Stepped { leader: String, by_ns: i64 },
    /// The path delay to `leader` moved from `from_ns` to `to_ns`, beyond the lock bound.
    PathDelayChanged {
        leader: String,
        from_ns: i64,
        to_ns: i64,
    },
}

impl ClockEvent {
    /// Its words for people, as its alert says it.
    pub fn text(&self) -> String {
        let (kind, said) = self.alert();
        Says::numbered(kind, said).text
    }

    /// The same as a line: the clocks' identities marked.
    pub fn line(&self) -> Line {
        let line = self.alert().1.line().unwrap_or_else(|| self.text().into());
        line.at(line::Level::Warn).of(Area::Clock)
    }

    pub(super) fn alert(&self) -> (AlertKind, Said) {
        match self {
            ClockEvent::Contested { leader } => {
                (AlertKind::LeaderContested, Said::leader_contested(leader))
            }
            ClockEvent::Stepped { leader, by_ns } => (
                AlertKind::LeaderStepped,
                Said::leader_stepped(*by_ns, leader),
            ),
            ClockEvent::PathDelayChanged {
                leader,
                from_ns,
                to_ns,
            } => (
                AlertKind::PathDelayJumped,
                Said::path_delay_jumped(*from_ns, *to_ns, leader),
            ),
        }
    }
}

/// The path-delay changes said while the PathDelayJumped alert stands.
#[derive(Clone, Copy, Debug)]
pub(super) struct PathChanges {
    /// The lowest and highest delay moved to, and how many changes.
    pub(super) low_ns: i64,
    pub(super) high_ns: i64,
    pub(super) count: u32,
    /// The delays the event log has said (from and to of each change logged).
    pub(super) logged_low_ns: i64,
    pub(super) logged_high_ns: i64,
}

/// A path-delay change while its alert stands is logged again only when it moves to a delay
/// this far beyond every delay already logged: Anyway Stream's lock bound (1 ms), the size of
/// change it says at all. Stream takes path delays from -1 ms to 10 ms only, so while the alert
/// stands at most about a dozen more lines are logged, however the delay wanders within.
pub const PATH_DELAY_LOG_STEP_NS: i64 = 1_000_000;

/// The start of the PTP counts' window, and what its rate is judged against.
#[derive(Clone, Copy, Debug)]
pub(super) struct PtpWindow {
    pub(super) from_ms: u64,
    pub(super) syncs: u64,
    pub(super) limited: u64,
    pub(super) leader: Option<[u8; 8]>,
    pub(super) log: Option<i8>,
}

/// The Sync rate a leader states (logMessageInterval, log2 seconds), a second: only for -7 (128
/// a second) to 4 (one each 16 s). 127 says none is stated; any other value is out of what any
/// profile uses, perhaps forged, and is not held against the Syncs.
pub fn stated_rate(log: Option<i8>) -> Option<f64> {
    log.filter(|l| (-7..=4).contains(l))
        .map(|l| 2f64.powi(-i32::from(l)))
}

/// The clock's health over the last SUMMARY_MS.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClockSummary {
    pub path_delay_ns: Option<i64>,
    pub offset_range_ns: Option<(i64, i64)>,
    pub jitter_range_ns: Option<(i64, i64)>,
    /// Since the engine started.
    pub leader_changes: u64,
}

/// A clock identity as `00-1D-C1-FF-FE-12-34-56` read back to its bytes.
pub fn identity_bytes(text: &str) -> Option<[u8; 8]> {
    let mut out = [0u8; 8];
    let mut parts = text.split('-');
    for byte in &mut out {
        let p = parts.next()?;
        if p.len() != 2 {
            return None;
        }
        *byte = u8::from_str_radix(p, 16).ok()?;
    }
    parts.next().is_none().then_some(out)
}

/// The bytes of a clock identity as the extension writes it.
pub fn identity_text(id: &[u8; 8]) -> String {
    id.iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join("-")
}

impl Health {
    pub(super) fn clock_point(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        c: &ClockState,
        out: &mut Vec<Change>,
    ) {
        let leader = c.leader.as_deref().and_then(identity_bytes);
        self.clock.push(ClockPoint {
            at_ms: now_ms,
            unix_ms,
            role: c.role,
            locked: c.locked,
            offset_ns: c.offset_ns,
            path_delay_ns: c.path_delay_ns,
            jitter_ns: c.jitter_ns,
            leader,
        });
        let bad = c.role != ClockRole::None && !c.locked;
        match self.clock_unlocked.step(
            now_ms,
            Some(bad),
            CLOCK_UNLOCKED_RAISE_MS,
            CLOCK_UNLOCKED_CLEAR_MS,
        ) {
            Some(true) => {
                let says = Says::numbered(AlertKind::ClockUnlocked, Said::unlocked());
                self.raise(AlertKind::ClockUnlocked, 0, unix_ms, says, out);
            }
            Some(false) => self.clear(AlertKind::ClockUnlocked, 0, out),
            None => {}
        }
        // A change of leader is from one known leader to another: losing the leader is the
        // unlocked alert's, and the first one found is no change.
        if let Some(to) = leader {
            if self.leader.is_some_and(|from| from != to) {
                let from = self.leader;
                self.leader_changes += 1;
                self.leader_changed_ms = Some(now_ms);
                out.push(Change::LeaderChanged { from, to: Some(to) });
                let from = from.map(|f| identity_text(&f)).unwrap_or_default();
                let said = Said::leader_changed(&from, &identity_text(&to));
                // Still raised: it says the newest change and holds again.
                let says = Says::numbered(AlertKind::LeaderChanged, said);
                self.raise_or_say(AlertKind::LeaderChanged, unix_ms, says, out);
            }
            if self.leader.is_some_and(|from| from != to) {
                self.thrashing(now_ms, unix_ms, self.leader, to, out);
            }
            self.leader = Some(to);
        }
        if self
            .recent_changes
            .back()
            .is_some_and(|&(at, _)| now_ms.saturating_sub(at) >= THRASHING_SPAN_MS)
        {
            self.recent_changes.clear();
            self.clear(AlertKind::LeaderThrashing, 0, out);
        }
        self.held_point(now_ms, out);
        if self
            .leader_changed_ms
            .is_some_and(|at| now_ms.saturating_sub(at) >= LEADER_CHANGED_HOLD_MS)
        {
            self.leader_changed_ms = None;
            self.clear(AlertKind::LeaderChanged, 0, out);
        }
    }

    /// A leader change at `now_ms`: thrashing is raised (or says the newest) once
    /// THRASHING_CHANGES fall within THRASHING_SPAN_MS. Only the newest few are kept.
    pub(super) fn thrashing(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        from: Option<[u8; 8]>,
        to: [u8; 8],
        out: &mut Vec<Change>,
    ) {
        if self.recent_changes.is_empty() {
            if let Some(from) = from {
                // The leader before the first change is one of the clocks taking turns.
                self.recent_changes.push_back((u64::MAX, from));
            }
        }
        self.recent_changes.push_back((now_ms, to));
        while self.recent_changes.len() > THRASHING_CHANGES + 1 {
            self.recent_changes.pop_front();
        }
        let changes = self
            .recent_changes
            .iter()
            .filter(|&&(at, _)| at != u64::MAX && now_ms.saturating_sub(at) < THRASHING_SPAN_MS)
            .count();
        if changes < THRASHING_CHANGES {
            return;
        }
        let mut clocks: Vec<String> = Vec::new();
        for (_, id) in &self.recent_changes {
            let text = identity_text(id);
            if !clocks.contains(&text) {
                clocks.push(text);
            }
        }
        let said = Said::leader_thrashing(changes as u64, THRASHING_SPAN_MS, &clocks);
        let says = Says::numbered(AlertKind::LeaderThrashing, said);
        self.raise_or_say(AlertKind::LeaderThrashing, unix_ms, says, out);
    }

    /// What the engine's PTP clock told of (Anyway Stream's events): raised, or the standing
    /// alert says the newest, held PTP_EVENT_HOLD_MS from the next point.
    ///
    /// A step of the leader while its alert stands is not said alone: the alert keeps the
    /// largest step, how many there were and the last, so a large step followed by a small one
    /// (a relock just over the slew limit) still reads as the large one.
    pub fn clock_event(&mut self, unix_ms: u64, event: &ClockEvent) -> Vec<Change> {
        let (kind, mut said) = event.alert();
        if let ClockEvent::Stepped { leader, by_ns } = event {
            if !self.standing(kind) {
                self.steps = None;
            }
            let (largest, largest_leader, _, count) =
                self.steps
                    .take()
                    .unwrap_or((*by_ns, leader.clone(), *by_ns, 0));
            let (largest, largest_leader) = if by_ns.unsigned_abs() > largest.unsigned_abs() {
                (*by_ns, leader.clone())
            } else {
                (largest, largest_leader)
            };
            let count = count + 1;
            if count > 1 {
                said = Said::leader_stepped_several(
                    (largest, &largest_leader),
                    count,
                    (*by_ns, leader),
                );
            }
            self.steps = Some((largest, largest_leader, *by_ns, count));
        }
        if let ClockEvent::PathDelayChanged {
            leader,
            from_ns,
            to_ns,
        } = event
        {
            let news = self.is_news(event);
            if !self.standing(kind) {
                self.path = None;
            }
            let p = self.path.get_or_insert(PathChanges {
                low_ns: *to_ns,
                high_ns: *to_ns,
                count: 0,
                logged_low_ns: (*from_ns).min(*to_ns),
                logged_high_ns: (*from_ns).max(*to_ns),
            });
            p.count += 1;
            p.low_ns = p.low_ns.min(*to_ns);
            p.high_ns = p.high_ns.max(*to_ns);
            if news {
                p.logged_low_ns = p.logged_low_ns.min(*from_ns).min(*to_ns);
                p.logged_high_ns = p.logged_high_ns.max(*from_ns).max(*to_ns);
            }
            if p.count > 1 {
                said = Said::path_delay_jumped_several(
                    (*from_ns, *to_ns),
                    leader,
                    p.count,
                    (p.low_ns, p.high_ns),
                );
            }
        }
        self.raise_held(kind, PTP_EVENT_HOLD_MS, unix_ms, Says::numbered(kind, said))
    }

    /// What the PTP clock counts now (`None` while no clock runs), read each pass (ER 1009 5.4
    /// to 5.9, 5.12). Over windows of PTP_WINDOW_MS, the Syncs from the leader followed against
    /// the rate it states (kept as [`Health::sync_ratio`]) and the management messages refused
    /// for their rate: Syncs beyond PTP_EXCESS_RATIO times the stated rate, or any management
    /// message refused for its rate, raise PtpExcessTraffic at once; it clears after
    /// PTP_EXCESS_CLEAR_MS of windows within. A step held by the step guard raises StepHeld
    /// while it is held.
    pub fn ptp(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        counts: Option<&crate::network::PtpCounts>,
    ) -> Vec<Change> {
        let mut out = Vec::new();
        let Some(p) = counts else {
            self.ptp_window = None;
            self.sync_ratio = None;
            if self.excess.reset() {
                self.clear(AlertKind::PtpExcessTraffic, 0, &mut out);
            }
            return out;
        };
        let log = p.leader_sync_log_interval;
        if stated_rate(log).is_none() {
            // Not following, no Sync yet, none stated (127) or a suspect interval: no rate to
            // compare.
            self.sync_ratio = None;
        }
        let now = PtpWindow {
            from_ms: now_ms,
            syncs: p.leader_syncs,
            limited: p.management_rate_limited,
            leader: p.leader,
            log,
        };
        let Some(w) = self.ptp_window else {
            self.ptp_window = Some(now);
            return out;
        };
        if p.leader_syncs < w.syncs || p.management_rate_limited < w.limited {
            // The clock started again: its counts did too.
            self.ptp_window = Some(now);
            self.sync_ratio = None;
            return out;
        }
        if p.leader != w.leader || log != w.log {
            // The Syncs counted span the leaders, but the rate stated is the one now: the
            // window starts again, with no verdict on the one it cut.
            self.ptp_window = Some(now);
            self.sync_ratio = None;
            return out;
        }
        let span_ms = now_ms.saturating_sub(w.from_ms);
        if span_ms < PTP_WINDOW_MS {
            return out;
        }
        self.ptp_window = Some(now);
        let seconds = span_ms as f64 / 1000.0;
        let rate = (p.leader_syncs - w.syncs) as f64 / seconds;
        let stated = stated_rate(log);
        self.sync_ratio = stated.map(|stated| rate / stated);
        let refused = p.management_rate_limited - w.limited;
        let said = match (self.sync_ratio, stated) {
            (Some(ratio), Some(stated)) if ratio > PTP_EXCESS_RATIO => {
                Some(Said::sync_rate(rate, stated))
            }
            _ if refused > 0 => Some(Said::management_refused(refused, span_ms)),
            _ => None,
        };
        let bad = said.is_some();
        let turned = self.excess.step(now_ms, Some(bad), 0, PTP_EXCESS_CLEAR_MS);
        if turned == Some(false) {
            self.clear(AlertKind::PtpExcessTraffic, 0, &mut out);
        } else if let (true, Some(said)) = (self.excess.raised, said) {
            let says = Says::numbered(AlertKind::PtpExcessTraffic, said);
            self.raise_or_say(AlertKind::PtpExcessTraffic, unix_ms, says, &mut out);
        }
        out
    }

    /// The steps the step guard holds now, by PTP domain (every running clock's, not only the
    /// engine's own domain's: a stream can name another): one StepHeld alert for each domain
    /// that holds one, naming it and the size, cleared when that domain holds none.
    pub fn steps_held(&mut self, unix_ms: u64, held: &[(u8, i64)]) -> Vec<Change> {
        let mut out = Vec::new();
        let gone: Vec<u8> = self
            .held_steps
            .keys()
            .filter(|d| !held.iter().any(|(h, _)| h == *d))
            .copied()
            .collect();
        for domain in gone {
            if let Some(seq) = self.held_steps.remove(&domain) {
                for a in self.take_alerts(|a| a.seq == seq) {
                    out.push(Change::Cleared(a));
                }
            }
        }
        for &(domain, by_ns) in held {
            let says = Says::numbered(AlertKind::StepHeld, Said::step_held(by_ns, domain));
            match self.held_steps.get(&domain) {
                Some(seq) => {
                    if let Some(a) = self.alerts.iter_mut().find(|a| a.seq == *seq) {
                        a.say(says);
                    }
                }
                None => {
                    self.raise(AlertKind::StepHeld, 0, unix_ms, says, &mut out);
                    self.held_steps.insert(domain, self.next_seq - 1);
                }
            }
        }
        out
    }

    /// The grandmasters the trusted-leader list refused in the last minute (F61), as the engine
    /// read them from its clocks: one LeaderRefused alert while there is any, whose text names
    /// them and follows the list; cleared when there is none.
    pub fn leaders_refused(&mut self, unix_ms: u64, refused: &[String]) -> Vec<Change> {
        let mut out = Vec::new();
        if refused.is_empty() {
            self.clear(AlertKind::LeaderRefused, 0, &mut out);
            return out;
        }
        let kind = AlertKind::LeaderRefused;
        let says = match Said::leader_refused(refused) {
            Some(said) => Says::numbered(kind, said),
            None => {
                // More than one sentence holds.
                let (first, rest) = refused.split_at(DETAILS_MAX.min(refused.len()));
                let first = Said::leader_refused(first).and_then(|s| s.line());
                let rest = rest.chunks(DETAILS_MAX).map(|c| {
                    let all = line::joined(c.iter().map(line::id), ", ");
                    entry!(Warn, Clock, ", {}", all)
                });
                let line = rest.fold(first.unwrap_or("".into()), Line::followed_by);
                Says::line(line)
            }
        };
        self.raise_or_say(kind, unix_ms, says, &mut out);
        out
    }

    /// The Sync rate from the leader followed over the last window against the rate it states
    /// (1 as stated); None while not following, or before the leader states its interval.
    pub fn sync_ratio(&self) -> Option<f64> {
        self.sync_ratio
    }

    /// Whether the event log takes `event`: not when its standing alert already says it word
    /// for word (a contested leader said again each minute), nor a path-delay change, while its
    /// alert stands, to a delay within PATH_DELAY_LOG_STEP_NS of those already logged (a
    /// wandering Wi-Fi delay). The alert holds every one either way.
    pub fn is_news(&self, event: &ClockEvent) -> bool {
        if matches!(event, ClockEvent::Contested { .. }) && self.says_already(event) {
            return false;
        }
        match (event, self.path) {
            (ClockEvent::PathDelayChanged { to_ns, .. }, Some(p))
                if self.standing(AlertKind::PathDelayJumped) =>
            {
                *to_ns < p.logged_low_ns - PATH_DELAY_LOG_STEP_NS
                    || *to_ns > p.logged_high_ns + PATH_DELAY_LOG_STEP_NS
            }
            _ => true,
        }
    }

    /// Whether what `event` says already stands, word for word, in its alert: a repeat (a
    /// contested leader said again each minute) that the event log need not take again.
    pub fn says_already(&self, event: &ClockEvent) -> bool {
        let (kind, _) = event.alert();
        let text = event.text();
        self.alerts
            .iter()
            .any(|a| a.kind == kind && a.endpoint == 0 && a.text == text)
    }

    /// The clock role was set by a controller on another host: `detail` says to what, by whom
    /// and from where. Held ROLE_CHANGED_HOLD_MS from the next point.
    pub fn role_changed(&mut self, unix_ms: u64, detail: Line) -> Vec<Change> {
        self.raise_held(
            AlertKind::ClockRoleChanged,
            ROLE_CHANGED_HOLD_MS,
            unix_ms,
            Says::marked(AlertKind::ClockRoleChanged, detail),
        )
    }

    /// The clock's points, newest first.
    pub fn clock_history(&self) -> impl Iterator<Item = &ClockPoint> + '_ {
        self.clock.newest_first()
    }

    pub fn clock_summary(&self) -> ClockSummary {
        let newest = self.clock.newest().map_or(0, |p| p.at_ms);
        let widen = |r: Option<(i64, i64)>, v: Option<i64>| match (r, v) {
            (r, None) => r,
            (None, Some(v)) => Some((v, v)),
            (Some((lo, hi)), Some(v)) => Some((v.min(lo), v.max(hi))),
        };
        let (mut offset, mut jitter) = (None, None);
        for p in self
            .clock
            .newest_first()
            .take_while(|p| newest.saturating_sub(p.at_ms) < SUMMARY_MS)
        {
            offset = widen(offset, p.offset_ns);
            jitter = widen(jitter, p.jitter_ns);
        }
        ClockSummary {
            path_delay_ns: self.clock.newest().and_then(|p| p.path_delay_ns),
            offset_range_ns: offset,
            jitter_range_ns: jitter,
            leader_changes: self.leader_changes,
        }
    }
}
