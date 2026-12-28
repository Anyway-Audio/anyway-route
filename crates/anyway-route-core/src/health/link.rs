// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! A received stream's health: its points, its grade, and the alerts of them.

use super::*;

/// One point of a subscription's history: what happened in the second before it. Kept small
/// (32 bytes), since each subscription keeps HISTORY_POINTS of them: a second's counts fit a
/// u32 (they saturate there), and a headroom an f32.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LinkPoint {
    /// When it was taken on the engine's monotonic clock (see [`ClockPoint::at_ms`]).
    pub at_ms: u64,
    pub lost: u32,
    pub late: u32,
    pub resyncs: u32,
    /// Its tightest headroom in the second, in ms; NaN when no block was played (see
    /// [`LinkPoint::headroom`]).
    pub headroom_ms: f32,
    /// It was missing (fine state Missing) at the point.
    pub missing: bool,
}

impl LinkPoint {
    /// Its tightest headroom in the second, in ms; None when no block was played.
    pub fn headroom(&self) -> Option<f64> {
        (!self.headroom_ms.is_nan()).then_some(f64::from(self.headroom_ms))
    }
}

/// A link's grade, as the page shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Grade {
    /// Disabled: nothing to grade.
    Off,
    Ok,
    Warn,
    Fail,
}

impl Grade {
    pub fn number(self) -> u8 {
        match self {
            Grade::Off => 0,
            Grade::Ok => 1,
            Grade::Warn => 2,
            Grade::Fail => 3,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Grade::Off => "off",
            Grade::Ok => "ok",
            Grade::Warn => "warn",
            Grade::Fail => "fail",
        }
    }
}

/// What the core gives for one subscription at a point.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkInput {
    pub id: u32,
    pub enabled: bool,
    pub fine: Fine,
    pub flags: Flags,
    /// Alert 23 says why it is silent, and that packets come: Silence does not say that none do.
    pub explained: bool,
    /// Its counts since the engine started.
    pub since_start: Counts,
}

/// One subscription's health, as GetHealth and /metrics read it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LinkSummary {
    pub id: u32,
    pub grade: Option<Grade>,
    /// Over the last SUMMARY_MS.
    pub lost: u64,
    pub late: u64,
    pub resyncs: u64,
    /// Seconds missing.
    pub missing_s: u64,
    /// The tightest headroom over the last RECENT_MS, in ms.
    pub headroom_ms: Option<f64>,
    /// Times it went missing since the engine started.
    pub missing_total: u64,
}

pub(super) struct Link {
    pub(super) history: Ring<LinkPoint>,
    /// The counts at the last point.
    pub(super) last: Option<Counts>,
    /// The tightest headroom since the last point.
    pub(super) headroom_ms: Option<f64>,
    pub(super) fine: Fine,
    pub(super) enabled: bool,
    pub(super) was_missing: bool,
    pub(super) missing_total: u64,
    pub(super) silence: Hyst,
    pub(super) sync_lost: Hyst,
    pub(super) resyncing: Hyst,
    pub(super) margin_low: Hyst,
}

impl Link {
    pub(super) fn new() -> Link {
        Link {
            history: Ring::new(HISTORY_POINTS),
            last: None,
            headroom_ms: None,
            fine: Fine::Missing,
            enabled: false,
            was_missing: false,
            missing_total: 0,
            silence: Hyst::default(),
            sync_lost: Hyst::default(),
            resyncing: Hyst::default(),
            margin_low: Hyst::default(),
        }
    }
}

impl Health {
    /// A subscription's tightest headroom in a pass: its margin, in ms, and its player's reach.
    /// A subscription not seen yet gets its ring here (the next point forgets it if it went).
    pub fn margin(&mut self, id: u32, margin_ms: Option<f64>, reach_frames: u32, rate: u32) {
        let (Some(margin), true) = (margin_ms, rate > 0) else {
            return;
        };
        let headroom = margin + f64::from(reach_frames) * 1000.0 / f64::from(rate);
        if !headroom.is_finite() {
            return;
        }
        let link = self.links.entry(id).or_insert_with(Link::new);
        link.headroom_ms = Some(link.headroom_ms.map_or(headroom, |h| h.min(headroom)));
    }

    pub(super) fn link_point(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        l: &LinkInput,
        out: &mut Vec<Change>,
    ) {
        let second =
            |now: u64, then: u64| u32::try_from(now.saturating_sub(then)).unwrap_or(u32::MAX);
        let link = self.links.entry(l.id).or_insert_with(Link::new);
        let c = l.since_start;
        let last = link.last.unwrap_or(c);
        let missing = l.enabled && l.fine == Fine::Missing;
        let headroom = link.headroom_ms.take();
        link.history.push(LinkPoint {
            at_ms: now_ms,
            lost: second(c.lost, last.lost),
            late: second(c.late, last.late),
            resyncs: second(c.resyncs, last.resyncs),
            headroom_ms: headroom.map_or(f32::NAN, |h| h as f32),
            missing,
        });
        link.last = Some(c);
        if missing && !link.was_missing {
            link.missing_total += 1;
        }
        link.was_missing = missing;
        link.fine = l.fine;
        link.enabled = l.enabled;
        let receiving = l.fine == Fine::Receiving;
        let mut steps = Vec::new();
        if !l.enabled {
            for (kind, h) in [
                (AlertKind::Silence, &mut link.silence),
                (AlertKind::SyncLost, &mut link.sync_lost),
                (AlertKind::Resyncing, &mut link.resyncing),
                (AlertKind::MarginLow, &mut link.margin_low),
            ] {
                if h.reset() {
                    steps.push((kind, false));
                }
            }
        } else {
            // A second neither missing nor receiving (found, or a state that plays nothing)
            // agrees with the alert as it stands: it stops a change on its way, so a raise
            // or a clear needs its whole time held without a break.
            let silence = match l.fine {
                Fine::Missing => Some(!l.explained),
                Fine::Receiving => Some(false),
                _ => Some(link.silence.raised),
            };
            // Likewise a headroom between the two thresholds; only a second with no block
            // played moves it neither way (it gives no reading).
            let margin = headroom.filter(|_| receiving).map(|h| {
                if h < MARGIN_LOW_MS {
                    true
                } else if h >= MARGIN_OK_MS {
                    false
                } else {
                    link.margin_low.raised
                }
            });
            let margin = if receiving { margin } else { Some(false) };
            let rules = [
                (
                    AlertKind::Silence,
                    &mut link.silence,
                    silence,
                    SILENCE_RAISE_MS,
                    SILENCE_CLEAR_MS,
                ),
                (
                    AlertKind::SyncLost,
                    &mut link.sync_lost,
                    Some(l.flags.clock_holdover),
                    SYNC_LOST_RAISE_MS,
                    SYNC_LOST_CLEAR_MS,
                ),
                (
                    AlertKind::Resyncing,
                    &mut link.resyncing,
                    Some(l.flags.resyncing),
                    0,
                    0,
                ),
                (
                    AlertKind::MarginLow,
                    &mut link.margin_low,
                    margin,
                    MARGIN_LOW_RAISE_MS,
                    // Leaving Receiving clears it at once: the state says why.
                    if receiving { MARGIN_LOW_CLEAR_MS } else { 0 },
                ),
            ];
            for (kind, h, bad, raise, clear) in rules {
                if let Some(up) = h.step(now_ms, bad, raise, clear) {
                    steps.push((kind, up));
                }
            }
        }
        for (kind, up) in steps {
            if up {
                self.raise(kind, l.id, unix_ms, Says::plain(kind, ""), out);
            } else {
                self.clear(kind, l.id, out);
            }
        }
    }

    /// A subscription's points, newest first; none for one not seen.
    pub fn link_history(&self, id: u32) -> Vec<LinkPoint> {
        self.links
            .get(&id)
            .map(|l| l.history.newest_first().copied().collect())
            .unwrap_or_default()
    }

    /// A subscription's newest point; none for one not seen or with no point yet.
    pub fn link_newest(&self, id: u32) -> Option<LinkPoint> {
        self.links.get(&id)?.history.newest().copied()
    }

    /// A subscription's summary and grade; None for one not seen yet.
    pub fn link_summary(&self, id: u32) -> Option<LinkSummary> {
        let link = self.links.get(&id)?;
        let newest = link.history.newest().map_or(0, |p| p.at_ms);
        let mut s = LinkSummary {
            id,
            missing_total: link.missing_total,
            ..LinkSummary::default()
        };
        let (mut recent_counts, mut any) = (0, false);
        for p in link.history.newest_first() {
            let age = newest.saturating_sub(p.at_ms);
            if age >= SUMMARY_MS {
                break;
            }
            any = true;
            let (lost, late, resyncs) =
                (u64::from(p.lost), u64::from(p.late), u64::from(p.resyncs));
            s.lost += lost;
            s.late += late;
            s.resyncs += resyncs;
            s.missing_s += u64::from(p.missing);
            if age < RECENT_MS {
                recent_counts += lost + late + resyncs;
                if let Some(h) = p.headroom() {
                    s.headroom_ms = Some(s.headroom_ms.map_or(h, |m: f64| m.min(h)));
                }
            }
        }
        if any {
            s.grade = Some(self.grade(id, link, recent_counts));
        }
        Some(s)
    }

    pub(super) fn grade(&self, id: u32, link: &Link, recent_counts: u64) -> Grade {
        if !link.enabled {
            return Grade::Off;
        }
        let worst = self
            .alerts
            .iter()
            .filter(|a| a.endpoint == id)
            .map(Alert::level)
            .max();
        match (worst, link.fine) {
            (Some(Level::Fail), _)
            | (
                _,
                Fine::Missing
                | Fine::Conflict
                | Fine::FormatMismatch
                | Fine::NoOutputDevice
                | Fine::NoOutputs
                | Fine::Held,
            ) => Grade::Fail,
            (Some(Level::Warn), _) | (_, Fine::Found) => Grade::Warn,
            _ if recent_counts > 0 => Grade::Warn,
            _ => Grade::Ok,
        }
    }
}
