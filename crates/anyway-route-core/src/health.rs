// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Network health: a short history of the engine's PTP clock and of each subscription, and the
//! alerts read from it. Pure: no I/O, no threads, no clock but the times each call is given.
//!
//! **The history.** Once a second ([`SAMPLE_MS`]) the engine's clock (offset, path delay,
//! jitter, leader, lock) and each subscription's counts (lost, late and resyncs in that second,
//! whether it was missing, its tightest margin) are kept as one point, in rings of
//! [`HISTORY_POINTS`] points (5 minutes). Each ring is allocated once, when the clock or the
//! subscription is first seen; a point is a few plain numbers, so taking one allocates
//! nothing, and no packet ever passes through here (the engine's passes give the counts its
//! sessions keep).
//!
//! **The alerts**, each with hysteresis: raised only once its condition has held for the time
//! given, and cleared only once the opposite has held for the time given, so a condition that
//! comes and goes stays raised rather than raised and cleared by turns. Times are measured on
//! the points, so in fact they are up to a second longer.
//!
//! | Alert | Level | Raised when | Cleared when |
//! |---|---|---|---|
//! | clock unlocked | fail | a PTP clock runs and is not locked for 10 s | locked for 10 s, or no clock runs for 10 s |
//! | leader changed | warn | the leader followed changes from one known leader to another | no change for 60 s |
//! | silence | fail | an enabled subscription is missing (no packet for 2 s, rule 9) for 5 s | receiving for 5 s; at once when disabled |
//! | sync lost | warn | the clock a subscription is timed by lost its lock (flag 4, clock holdover) for 2 s | the flag down for 10 s |
//! | resyncing | warn | flag 512 (rule 18, its own hysteresis) is set | it is cleared |
//! | still heard | warn | a stream chosen for an output has not come for 2 s, and the one before is heard there | it has come, or the output plays nothing any more |
//! | margin low | warn | receiving, with a headroom under 1 ms in every second for 3 s | 2 ms or more in every second for 10 s |
//!
//! Four more are about the patch file and stand for the engine's life, from its start
//! ([`Health::stand`]); a restart that reads the file whole clears them:
//!
//! | Alert | Level | Raised when |
//! |---|---|---|
//! | patch recovered | warn | the patch file was damaged and its previous copy was read in its place |
//! | patch unreadable | fail | neither the patch file nor its previous copy could be read: an empty patch |
//! | changes not kept | warn | read-only (`--read-only`): changes are kept in memory only |
//! | pinned | warn | pinned (`--pinned`): the file decides, and changes are refused |
//!
//! The headroom is the tightest margin of a second (between the newest frame received and the
//! furthest one a block needed) plus the reach of the player's resampler: how much later the
//! packets could have come before silence was played. A second with no block played moves
//! neither way; a second between 1 and 2 ms agrees with the alert as it stands, so it stops a
//! raise or a clear on its way (each needs its whole time held without a break). For silence,
//! likewise, a second neither missing nor receiving (found, say) agrees with it as it stands.
//!
//! **Why these numbers** (all provisional):
//! - Clock unlocked, 10 s: a best-master election, or a leader's restart, unlocks a follower for
//!   a few seconds as a matter of course; an alert should mean it did not settle.
//! - Leader changed, held 60 s: a change is worth seeing, but once is enough; a further change
//!   within the minute holds it again rather than raising another.
//! - Silence, 5 s on top of rule 9's 2 s: a sender that restarts, or a switch port that comes
//!   back, is missing for a few seconds; 7 s in all with no packet is a stream that went.
//! - Sync lost, 2 s up, 10 s down: holdover plays on, so it is a warning; quick to say, slow to
//!   take back, as the lock tends to come and go before it holds.
//! - Margin low, under 1 ms, back at 2 ms: 1 ms is one AES67 packet time (the default), so under
//!   it one late packet more is a gap; 2 ms, two packets, is a clear margin again, and the gap
//!   between them keeps a link that sits at the edge from raising and clearing by turns.
//!
//! **What an alert says.** Its English, always; and for the clock's alerts the message's number and
//! details it was made from ([`crate::words`]), for a screen in another language. The two are set
//! together, and only when the English changes: a step of 1.50001 ms after one of 1.5 ms reads the
//! same, so it is no change.
//!
//! **Cost.** Each subscription keeps HISTORY_POINTS points of 32 bytes (about 9.4 KiB); the
//! clock keeps HISTORY_POINTS of 80 bytes (about 23.4 KiB) once. A point is taken once a second,
//! and costs one step for each subscription.

use crate::entry;
use crate::line::{self, Area, Line};
use std::collections::{BTreeMap, BTreeSet};

use crate::dropouts::Counts;
use crate::network::{ClockRole, ClockState};
use crate::resolve::{Fine, Flags};
use crate::words::Said;

mod alert;
mod clock;
mod link;

pub use alert::*;
pub use clock::*;
pub use link::*;

/// How often a point is taken.
pub const SAMPLE_MS: u64 = 1_000;
/// Points kept in each ring: 5 minutes at one a second.
pub const HISTORY_POINTS: usize = 300;
/// The span the summaries are read over (GetHealth, /metrics).
pub const SUMMARY_MS: u64 = 60_000;
/// The span the tightest headroom and the counts that grade a link are read over.
pub const RECENT_MS: u64 = 10_000;

pub const CLOCK_UNLOCKED_RAISE_MS: u64 = 10_000;
pub const CLOCK_UNLOCKED_CLEAR_MS: u64 = 10_000;
pub const LEADER_CHANGED_HOLD_MS: u64 = 60_000;
/// Leader changes within this span that make thrashing (ER 1009 5.11), and how long without a
/// change clears it.
pub const THRASHING_SPAN_MS: u64 = 600_000;
pub const THRASHING_CHANGES: usize = 3;
/// How long a contested master, a step of the leader's time or a path delay jump stays raised
/// after the newest.
pub const PTP_EVENT_HOLD_MS: u64 = 600_000;
/// The window the PTP counts are compared over.
pub const PTP_WINDOW_MS: u64 = 10_000;
/// Syncs beyond this many times the stated rate are excess traffic (ER 1009 review, S2).
pub const PTP_EXCESS_RATIO: f64 = 1.5;
/// Excess traffic clears after this long within.
pub const PTP_EXCESS_CLEAR_MS: u64 = 60_000;
/// How long a clock role set from another host stays raised.
pub const ROLE_CHANGED_HOLD_MS: u64 = 3_600_000;
pub const SILENCE_RAISE_MS: u64 = 5_000;
pub const SILENCE_CLEAR_MS: u64 = 5_000;
pub const SYNC_LOST_RAISE_MS: u64 = 2_000;
pub const SYNC_LOST_CLEAR_MS: u64 = 10_000;
pub const MARGIN_LOW_RAISE_MS: u64 = 3_000;
pub const MARGIN_LOW_CLEAR_MS: u64 = 10_000;
/// Headroom under this is low.
pub const MARGIN_LOW_MS: f64 = 1.0;
/// Headroom at or over this is enough again.
pub const MARGIN_OK_MS: f64 = 2.0;

/// A ring of at most its capacity of points, oldest dropped first. Allocated once.
#[derive(Clone, Debug)]
pub struct Ring<T: Copy + Default> {
    buf: Box<[T]>,
    /// The index of the oldest point.
    start: usize,
    len: usize,
}

impl<T: Copy + Default> Ring<T> {
    pub fn new(capacity: usize) -> Ring<T> {
        Ring {
            buf: vec![T::default(); capacity.max(1)].into_boxed_slice(),
            start: 0,
            len: 0,
        }
    }

    pub fn capacity(&self) -> usize {
        self.buf.len()
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Adds a point, dropping the oldest when full. Never allocates.
    pub fn push(&mut self, value: T) {
        let cap = self.buf.len();
        if self.len < cap {
            self.buf[(self.start + self.len) % cap] = value;
            self.len += 1;
        } else {
            self.buf[self.start] = value;
            self.start = (self.start + 1) % cap;
        }
    }

    /// The points, newest first.
    pub fn newest_first(&self) -> impl Iterator<Item = &T> + '_ {
        let cap = self.buf.len();
        (0..self.len)
            .rev()
            .map(move |i| &self.buf[(self.start + i) % cap])
    }

    pub fn newest(&self) -> Option<&T> {
        self.newest_first().next()
    }
}

/// What the alerts said at a point.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Raised(Alert),
    Cleared(Alert),
    /// The leader followed changed (from a known leader, or from none).
    LeaderChanged {
        from: Option<[u8; 8]>,
        to: Option<[u8; 8]>,
    },
}

/// A condition with hysteresis.
#[derive(Clone, Copy, Debug, Default)]
struct Hyst {
    raised: bool,
    /// Since when the opposite of `raised` has held.
    since_ms: Option<u64>,
}

impl Hyst {
    /// `bad`: Some(true) the condition holds, Some(false) it does not, None neither (no
    /// reading). Returns Some(raised) when it changes.
    fn step(
        &mut self,
        now_ms: u64,
        bad: Option<bool>,
        raise_ms: u64,
        clear_ms: u64,
    ) -> Option<bool> {
        let bad = bad?;
        if bad == self.raised {
            self.since_ms = None;
            return None;
        }
        let since = *self.since_ms.get_or_insert(now_ms);
        let wait = if self.raised { clear_ms } else { raise_ms };
        if now_ms.saturating_sub(since) >= wait {
            self.raised = bad;
            self.since_ms = None;
            Some(bad)
        } else {
            None
        }
    }

    fn reset(&mut self) -> bool {
        let was = self.raised;
        *self = Hyst::default();
        was
    }
}

/// The history and the alerts.
pub struct Health {
    clock: Ring<ClockPoint>,
    clock_unlocked: Hyst,
    /// The last known leader, and when it last changed.
    leader: Option<[u8; 8]>,
    leader_changed_ms: Option<u64>,
    leader_changes: u64,
    /// The recent leader changes (when, and the leader each changed to), for thrashing.
    recent_changes: std::collections::VecDeque<(u64, [u8; 8])>,
    /// Alerts held for a time after the newest that raised them, until when (None: from the
    /// next point, which gives the time they are measured on).
    held: BTreeMap<AlertKind, (u64, Option<u64>)>,
    /// The steps of the leader said while the LeaderStepped alert stands: the largest (by
    /// size), the last, and how many.
    steps: Option<(i64, String, i64, u32)>,
    /// The path-delay changes said while the PathDelayJumped alert stands.
    path: Option<PathChanges>,
    /// The start of the PTP counts' window: when, the Syncs from the master and the management
    /// messages refused for their rate by then.
    ptp_window: Option<PtpWindow>,
    /// The StepHeld alert of each PTP domain whose clock holds a step, by sequence number.
    held_steps: BTreeMap<u8, u64>,
    /// The Sync rate from the master over the last window against the stated one.
    sync_ratio: Option<f64>,
    excess: Hyst,
    links: BTreeMap<u32, Link>,
    alerts: Vec<Alert>,
    next_seq: u64,
    next_point_ms: Option<u64>,
    /// Alerts raised since the engine started, by kind.
    raised: BTreeMap<AlertKind, u64>,
}

impl Default for Health {
    fn default() -> Health {
        Health::new()
    }
}

impl Health {
    pub fn new() -> Health {
        Health {
            clock: Ring::new(HISTORY_POINTS),
            clock_unlocked: Hyst::default(),
            leader: None,
            leader_changed_ms: None,
            leader_changes: 0,
            recent_changes: std::collections::VecDeque::with_capacity(THRASHING_CHANGES + 1),
            held: BTreeMap::new(),
            steps: None,
            path: None,
            ptp_window: None,
            held_steps: BTreeMap::new(),
            sync_ratio: None,
            excess: Hyst::default(),
            links: BTreeMap::new(),
            alerts: Vec::new(),
            next_seq: 1,
            next_point_ms: None,
            raised: BTreeMap::new(),
        }
    }

    /// Whether [`Health::tick`] takes a point at `now_ms`: the caller can leave building its
    /// inputs until it does.
    pub fn due(&self, now_ms: u64) -> bool {
        self.next_point_ms.is_none_or(|at| now_ms >= at)
    }

    /// Takes a point if one is due ([`Health::due`]: SAMPLE_MS since the last), and says what
    /// the alerts did. Subscriptions not in `links` are forgotten, their alerts cleared.
    pub fn tick(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        clock: &ClockState,
        links: &[LinkInput],
    ) -> Vec<Change> {
        if !self.due(now_ms) {
            return Vec::new();
        }
        self.next_point_ms = Some(now_ms + SAMPLE_MS);
        let mut changes = Vec::new();
        self.clock_point(now_ms, unix_ms, clock, &mut changes);
        let present: BTreeSet<u32> = links.iter().map(|l| l.id).collect();
        let gone: Vec<u32> = self
            .links
            .keys()
            .filter(|id| !present.contains(id))
            .copied()
            .collect();
        for id in gone {
            self.links.remove(&id);
            for a in self.take_alerts(|a| a.endpoint == id) {
                changes.push(Change::Cleared(a));
            }
        }
        for input in links {
            self.link_point(now_ms, unix_ms, input, &mut changes);
        }
        changes
    }

    /// Raises an alert about the engine (endpoint 0) that stands until the engine stops: the
    /// patch file's alerts, which no point clears.
    pub fn stand(&mut self, kind: AlertKind, unix_ms: u64, detail: String) -> Change {
        let mut out = Vec::with_capacity(1);
        self.raise(kind, 0, unix_ms, Says::plain(kind, &detail), &mut out);
        out.remove(0)
    }

    /// Raises an alert about the engine (endpoint 0) while `on`, once, and clears it when not:
    /// for a condition the engine itself tells, not a point sampled (a list at its cap). While
    /// it stands, a new `detail` replaces its text (a count that moved) and `true` is returned:
    /// the alerts changed, though none was raised or cleared.
    pub fn hold(
        &mut self,
        kind: AlertKind,
        on: bool,
        unix_ms: u64,
        detail: String,
    ) -> (Vec<Change>, bool) {
        self.hold_at(kind, 0, on, unix_ms, detail)
    }

    /// [`Health::hold`], about subscription `endpoint` (0: the engine).
    pub fn hold_at(
        &mut self,
        kind: AlertKind,
        endpoint: u32,
        on: bool,
        unix_ms: u64,
        detail: String,
    ) -> (Vec<Change>, bool) {
        let says = on.then(|| Says::plain(kind, &detail));
        self.hold_saying(kind, endpoint, unix_ms, says)
    }

    /// The same, by a sentence of the table's.
    pub(crate) fn hold_said(
        &mut self,
        kind: AlertKind,
        endpoint: u32,
        unix_ms: u64,
        said: Option<Said>,
    ) -> (Vec<Change>, bool) {
        let says = said.map(|said| Says::numbered(kind, said));
        self.hold_saying(kind, endpoint, unix_ms, says)
    }

    /// The same, of a `detail` that knows its private parts; None: it does not hold.
    pub(crate) fn hold_marked(
        &mut self,
        kind: AlertKind,
        endpoint: u32,
        unix_ms: u64,
        detail: Option<Line>,
    ) -> (Vec<Change>, bool) {
        let says = detail.map(|d| Says::marked(kind, d));
        self.hold_saying(kind, endpoint, unix_ms, says)
    }

    fn hold_saying(
        &mut self,
        kind: AlertKind,
        endpoint: u32,
        unix_ms: u64,
        says: Option<Says>,
    ) -> (Vec<Change>, bool) {
        let mut out = Vec::new();
        let standing = self
            .alerts
            .iter_mut()
            .find(|a| a.kind == kind && a.endpoint == endpoint);
        match (says, standing) {
            (Some(says), None) => self.raise(kind, endpoint, unix_ms, says, &mut out),
            (Some(says), Some(a)) => return (out, a.say(says)),
            (None, Some(_)) => self.clear(kind, endpoint, &mut out),
            (None, None) => {}
        }
        (out, false)
    }

    /// Raises `kind` about the engine, or, while it stands, `says` is what it says now.
    fn raise_or_say(&mut self, kind: AlertKind, unix_ms: u64, says: Says, out: &mut Vec<Change>) {
        if let Some(a) = self
            .alerts
            .iter_mut()
            .find(|a| a.kind == kind && a.endpoint == 0)
        {
            a.say(says);
        } else {
            self.raise(kind, 0, unix_ms, says, out);
        }
    }

    /// Raises `kind` about the engine (or says the newest in it), held `hold_ms` from the next
    /// point.
    fn raise_held(
        &mut self,
        kind: AlertKind,
        hold_ms: u64,
        unix_ms: u64,
        says: Says,
    ) -> Vec<Change> {
        let mut out = Vec::new();
        self.raise_or_say(kind, unix_ms, says, &mut out);
        self.held.insert(kind, (hold_ms, None));
        out
    }

    /// Clears what was held long enough; starts the hold of what was raised since the last point.
    fn held_point(&mut self, now_ms: u64, out: &mut Vec<Change>) {
        let mut done = Vec::new();
        for (kind, (hold_ms, from)) in self.held.iter_mut() {
            let from = *from.get_or_insert(now_ms);
            if now_ms.saturating_sub(from) >= *hold_ms {
                done.push(*kind);
            }
        }
        for kind in done {
            self.held.remove(&kind);
            self.clear(kind, 0, out);
        }
    }

    /// Whether an alert of `kind` about the engine stands.
    fn standing(&self, kind: AlertKind) -> bool {
        self.alerts
            .iter()
            .any(|a| a.kind == kind && a.endpoint == 0)
    }

    fn raise(
        &mut self,
        kind: AlertKind,
        endpoint: u32,
        unix_ms: u64,
        says: Says,
        out: &mut Vec<Change>,
    ) {
        let alert = Alert {
            seq: self.next_seq,
            kind,
            endpoint,
            since_unix_ms: unix_ms,
            text: says.text,
            said: says.said,
            marked: says.marked,
        };
        self.next_seq += 1;
        *self.raised.entry(kind).or_default() += 1;
        self.alerts.push(alert.clone());
        out.push(Change::Raised(alert));
    }

    fn clear(&mut self, kind: AlertKind, endpoint: u32, out: &mut Vec<Change>) {
        for a in self.take_alerts(|a| a.kind == kind && a.endpoint == endpoint) {
            out.push(Change::Cleared(a));
        }
    }

    fn take_alerts(&mut self, which: impl Fn(&Alert) -> bool) -> Vec<Alert> {
        let (taken, kept) = std::mem::take(&mut self.alerts)
            .into_iter()
            .partition(which);
        self.alerts = kept;
        taken
    }

    /// The alerts raised now, oldest first.
    pub fn alerts(&self) -> &[Alert] {
        &self.alerts
    }

    /// Alerts raised since the engine started, by kind.
    pub fn raised_total(&self, kind: AlertKind) -> u64 {
        self.raised.get(&kind).copied().unwrap_or(0)
    }
}

#[cfg(test)]
mod tests;
