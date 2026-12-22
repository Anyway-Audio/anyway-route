// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The clocks, in words: an engine's clock as rows, its role and its rank among the clocks the
//! engines see (the best master clock algorithm's order), its health and its last minutes; the
//! Clocks tab's rows, one an engine; and the device page's clock (page.mjs's `clockRows`,
//! `clockRole`, `clockRanking`, `clockSummary`, `clockRankRows`, `clockHealthRows`,
//! `clockHistoryRows`, `buildView`'s clocks and `engineDetail`'s clock, their words unchanged).
//!
//! Still the page's: the items of the clocks no engine is (`otherClockItem`, which names a
//! Dante device by what DNS-SD found) and the leader alarms (`leaderAlarms`, which read the
//! leaders this browser trusts); both read [`ClockRanking`]'s `others` and `leaders`.

use serde::Serialize;

use anyway_control_face::numbers::{clock_known as known, clock_role as role};
use anyway_control_face::wire::{ClockEntry, ClockPointEntry, DeviceClockEntry, HealthEntry};

use super::{clock_role_word, clock_state_word, engines, Device};

/// page.mjs `NONE`.
const NONE: &str = "—";
const U: &str = "unknown";

/// A label and its value, as the clock's rows are drawn.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Row {
    pub label: String,
    pub value: String,
}

fn row(label: impl Into<String>, value: impl Into<String>) -> Row {
    Row {
        label: label.into(),
        value: value.into(),
    }
}

/// page.mjs `CLOCK_IDLE`: why an engine's clock idles (GetClock's role 0: no PTP clock runs).
pub const CLOCK_IDLE: &str =
    "no PTP clock runs until a stream is received or sent, or the clock is pinned";

/// `x` with `d` decimals, as JavaScript's `toFixed` gives it for `x` ≥ 0: the nearest, and of
/// two as near (a tie, exact in binary) the larger; Rust's own rounds a tie to even.
fn to_fixed(x: f64, d: usize) -> String {
    let exact = format!("{x:.60}");
    let tail = exact.split_once('.').map_or("", |(_, f)| f);
    let tie =
        tail.len() > d && tail[d..].starts_with('5') && tail[d + 1..].bytes().all(|b| b == b'0');
    if tie {
        let scale = 10f64.powi(d as i32);
        format!("{:.*}", d, ((x * scale).floor() + 1.0) / scale)
    } else {
        format!("{x:.d$}")
    }
}

/// Nanoseconds as text: ns, µs, ms or s; a sign when `signed` (page.mjs `formatNs`).
pub fn format_ns(ns: i64, signed: bool) -> String {
    let sign = match ns.signum() {
        1 if signed => "+",
        -1 => "−",
        _ => "",
    };
    let a = ns.unsigned_abs();
    let f = a as f64;
    match a {
        0..1000 => format!("{sign}{a} ns"),
        1000..1_000_000 => format!("{sign}{} µs", to_fixed(f / 1e3, 1)),
        1_000_000..1_000_000_000 => format!("{sign}{} ms", to_fixed(f / 1e6, 1)),
        _ => format!("{sign}{} s", to_fixed(f / 1e9, 2)),
    }
}

/// page.mjs `hex`: `0x` and upper-case hex digits, at least `width` of them.
fn hex(n: u16, width: usize) -> String {
    format!("0x{n:0width$X}")
}

/// A computer's clock as rows of words (page.mjs `clockRows`). A field the engine does not
/// know (its Known bit clear) says "unknown"; so does every field of an engine the page cannot
/// reach, has not read, or that does not report its clock.
pub fn clock_rows(clock: Option<&ClockEntry>, reachable: bool, reported: bool) -> Vec<Row> {
    const LABELS: [&str; 5] = ["Follows", "Offset", "Jitter", "Steadiness", "Timestamping"];
    let rest = |first: String, v: &str| {
        let mut rows = vec![row("Clock", first)];
        rows.extend(LABELS.iter().map(|l| row(*l, v)));
        rows
    };
    let c = match clock {
        Some(c) if reachable && reported => c,
        _ => {
            let why = if !reachable {
                "not reachable"
            } else if !reported {
                "not reported by this device"
            } else {
                "not read yet"
            };
            return rest(format!("unknown ({why})"), U);
        }
    };
    let has = |bit: u16| c.known & bit != 0;
    let words = match c.role {
        role::LEADING => "leading: it serves as a PTP master".to_string(),
        role::FOLLOWING if c.locked => "following, locked".into(),
        role::FOLLOWING => "following, not locked yet".into(),
        role::ALONE => "alone: free-running (no leader)".into(),
        role::NONE => format!("idle: {CLOCK_IDLE}"),
        _ => "no PTP clock".into(),
    };
    let first = format!("{words}, domain {}", c.domain);
    if c.role == role::NONE {
        // Nothing runs, so nothing is unknown: there is no offset, jitter or timestamping to know.
        return rest(first, NONE);
    }
    let follows = match c.role {
        role::LEADING => "nobody: it leads".to_string(),
        role::FOLLOWING => {
            let mut f = if has(known::LEADER_IDENTITY) {
                c.leader_identity.clone()
            } else {
                U.to_string()
            };
            if has(known::LEADER_QUALITY) {
                f += &format!(
                    " (priority1 {}, class {}, accuracy {}, variance {})",
                    c.leader_priority1,
                    c.leader_class,
                    hex(c.leader_accuracy.into(), 2),
                    hex(c.leader_variance, 4)
                );
            }
            f
        }
        role::ALONE => "nobody".into(),
        _ => U.into(),
    };
    let or_u = |bit: u16, s: String| if has(bit) { s } else { U.to_string() };
    let stamping = match c.timestamping {
        2 if has(known::TIMESTAMPING) => "hardware",
        1 if has(known::TIMESTAMPING) => "software",
        _ => U,
    };
    vec![
        row("Clock", first),
        row("Follows", follows),
        row("Offset", or_u(known::OFFSET, format_ns(c.offset_ns, true))),
        row("Jitter", or_u(known::JITTER, format_ns(c.jitter_ns, false))),
        row(
            "Steadiness",
            or_u(
                known::STEADINESS,
                format!("{} (offsetScaledLogVariance)", hex(c.steadiness, 4)),
            ),
        ),
        row("Timestamping", stamping),
    ]
}

/// The role an engine's clock settings keep: "primary", "backup" or "auto" (page.mjs
/// `clockRole`; the rule is the core's [`clock_role_word`]).
pub fn clock_role(clock: Option<&DeviceClockEntry>) -> &'static str {
    match clock.map(clock_role_word) {
        Some("Primary") => "primary",
        Some("Backup") => "backup",
        _ => "auto",
    }
}

/// How a person sets a clock Anyway cannot set, by its identity (page.mjs `handSetHint`; a
/// Dante device's identity starts with Audinate's OUI, `DANTE_OUI`).
pub fn hand_set_hint(identity: &str) -> String {
    if identity.to_ascii_uppercase().starts_with("00-1D-C1") {
        "a Dante device: Anyway cannot set it. To pin it, make it Preferred Leader in Dante Controller."
    } else {
        "not an Anyway engine: Anyway cannot set it. Set its priority1 by hand (the Anyway grandmaster appliance: PTP_PRIORITY1 in its site.env, 1 for primary, 2 for backup)."
    }
    .to_string()
}

/// One clock ranked: an engine's own (`engine` its key) or a leader an engine follows that is
/// no engine's (`engine` none, named by its identity). `tuple`: priority1, class, accuracy,
/// variance, priority2 (256 for a leader, whose priority2 is not said); `rank` from 1 in its
/// domain.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ranked {
    pub identity: String,
    pub engine: Option<String>,
    pub name: String,
    pub domain: u8,
    pub tuple: [u16; 5],
    pub rank: usize,
}

/// A clock that is no engine's (page.mjs `clockRanking`'s `others`): how to set it by hand,
/// whether it is its domain's leader, and the clocks of its domain.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OtherClock {
    pub identity: String,
    pub domain: u8,
    pub rank: usize,
    pub priority1: u8,
    pub hint: String,
    pub leads: bool,
    pub total: usize,
}

/// A domain's leader: the grandmaster the engines follow (the one most of them follow, the
/// better ranked of two alike), else the best ranked engine that serves.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Leader {
    pub identity: String,
    pub name: String,
    pub rank: Option<usize>,
    pub followers: Vec<String>,
}

/// Every clock the engines see, ranked as the best master clock algorithm ranks them (IEEE
/// 1588-2019 9.3.4: priority1, class, accuracy, variance, priority2, identity; lower wins),
/// within its PTP domain (page.mjs `clockRanking`). Its maps are lists, in the page's order;
/// its `byEngine`, `totals` and `others` are read from `ranked`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClockRanking {
    pub ranked: Vec<Ranked>,
    /// The clocks of the first clock's domain.
    pub total: usize,
    pub leaders: Vec<(u8, Leader)>,
    /// The engines' warnings: the engine's key and one warning, in the page's order.
    pub warnings: Vec<(String, String)>,
}

impl ClockRanking {
    /// Engine `key`'s rank (page.mjs `byEngine`).
    pub fn by_engine(&self, key: &str) -> Option<usize> {
        self.ranked
            .iter()
            .find(|x| x.engine.as_deref() == Some(key))
            .map(|x| x.rank)
    }

    pub fn leader(&self, domain: u8) -> Option<&Leader> {
        self.leaders.iter().find(|l| l.0 == domain).map(|l| &l.1)
    }

    /// The clocks of `domain`, else of the first clock's (page.mjs `totals?.get(d) ?? total`).
    pub fn total_of(&self, domain: u8) -> usize {
        match self.ranked.iter().filter(|x| x.domain == domain).count() {
            0 => self.total,
            n => n,
        }
    }

    /// The clocks that are no engine's (page.mjs `others`).
    pub fn others(&self) -> Vec<OtherClock> {
        let mut out = Vec::new();
        for x in &self.ranked {
            if x.engine.is_none() {
                out.push(OtherClock {
                    identity: x.identity.clone(),
                    domain: x.domain,
                    rank: x.rank,
                    priority1: x.tuple[0] as u8,
                    hint: hand_set_hint(&x.identity),
                    leads: self
                        .leader(x.domain)
                        .is_some_and(|l| l.identity == x.identity),
                    total: self.total_of(x.domain),
                });
            }
        }
        out
    }

    fn warnings_of<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a String> + 'a {
        self.warnings
            .iter()
            .filter(move |w| w.0 == key)
            .map(|w| &w.1)
    }
}

/// The clock of an engine the page reaches.
fn running(d: &Device) -> Option<&DeviceClockEntry> {
    d.clock.as_ref().filter(|_| d.reachable)
}

/// Engines' clocks ranked, in the order `engines` are given (page.mjs `clockRanking`): each
/// reachable engine's own dataset (one that only follows has none and is not ranked), and each
/// leader an engine follows that is not an engine. Only clocks some engine sees are here.
pub fn clock_ranking(engines: &[&Device]) -> ClockRanking {
    let mut all: Vec<Ranked> = Vec::new();
    let both = known::LEADER_IDENTITY | known::LEADER_QUALITY;
    // The engines' own datasets first (a later one over an earlier of the same clock), then
    // the leaders followed that are not among them.
    for leaders in [false, true] {
        for p in engines {
            let Some(c) = running(p).map(|c| &c.clock) else {
                continue;
            };
            let x = if !leaders {
                if c.known & known::OWN_DATASET == 0 || c.known & known::OWN_IDENTITY == 0 {
                    continue;
                }
                Ranked {
                    identity: c.own_identity.clone(),
                    engine: Some(p.id.clone()),
                    name: p.shown_name(),
                    domain: c.domain,
                    tuple: [
                        c.own_priority1.into(),
                        c.own_class.into(),
                        c.own_accuracy.into(),
                        c.own_variance,
                        c.own_priority2.into(),
                    ],
                    rank: 0,
                }
            } else {
                if c.role != role::FOLLOWING || c.known & both != both {
                    continue;
                }
                Ranked {
                    identity: c.leader_identity.clone(),
                    engine: None,
                    name: c.leader_identity.clone(),
                    domain: c.domain,
                    tuple: [
                        c.leader_priority1.into(),
                        c.leader_class.into(),
                        c.leader_accuracy.into(),
                        c.leader_variance,
                        256,
                    ],
                    rank: 0,
                }
            };
            match all
                .iter_mut()
                .find(|y| y.domain == x.domain && y.identity == x.identity)
            {
                Some(y) if !leaders => *y = x,
                Some(_) => {}
                None => all.push(x),
            }
        }
    }
    super::sort_with(&mut all, |a, b| {
        (a.domain, a.tuple)
            .cmp(&(b.domain, b.tuple))
            .then_with(|| a.identity.cmp(&b.identity))
    });
    for i in 0..all.len() {
        all[i].rank = 1 + all[..i]
            .iter()
            .filter(|y| y.domain == all[i].domain)
            .count();
    }
    let mut r = ClockRanking {
        ranked: all,
        ..ClockRanking::default()
    };
    let mut warnings: Vec<(String, String)> = Vec::new();
    for kept in ["primary", "backup"] {
        let pinned: Vec<(&Device, u8)> = engines
            .iter()
            .filter_map(|p| Some((*p, running(p)?)))
            .filter(|(_, c)| clock_role(Some(c)) == kept)
            .map(|(p, c)| (p, c.clock.domain))
            .collect();
        for (i, &(_, domain)) in pinned.iter().enumerate() {
            if pinned[..i].iter().any(|x| x.1 == domain) {
                continue;
            }
            let here: Vec<&Device> = pinned
                .iter()
                .filter(|x| x.1 == domain)
                .map(|x| x.0)
                .collect();
            if here.len() < 2 {
                continue;
            }
            let names: Vec<String> = here.iter().map(|p| p.shown_name()).collect();
            let names = names.join(" and ");
            for p in &here {
                warnings.push((p.id.clone(), format!("{names} are both pinned {kept} in domain {domain}: the better quality, then the lower identity, wins. Set one to another role.")));
            }
        }
    }
    for o in r
        .ranked
        .iter()
        .filter(|x| x.engine.is_none() && x.tuple[0] <= 2)
    {
        for p in engines {
            if running(p)
                .is_some_and(|c| c.clock.domain == o.domain && clock_role(Some(c)) != "auto")
            {
                warnings.push((p.id.clone(), format!("{} announces priority1 {}, as a pinned clock does: it ranks with the pins by its quality. {}", o.identity, o.tuple[0], hand_set_hint(&o.identity))));
            }
        }
    }
    r.warnings = warnings;
    let mut votes: Vec<(u8, String, Vec<String>)> = Vec::new();
    for p in engines {
        let Some(c) = running(p).map(|c| &c.clock) else {
            continue;
        };
        if c.role != role::FOLLOWING || c.known & known::LEADER_IDENTITY == 0 {
            continue;
        }
        match votes
            .iter_mut()
            .find(|v| v.0 == c.domain && v.1 == c.leader_identity)
        {
            Some(v) => v.2.push(p.shown_name()),
            None => votes.push((c.domain, c.leader_identity.clone(), vec![p.shown_name()])),
        }
    }
    for (domain, identity, followers) in votes {
        let x = r
            .ranked
            .iter()
            .find(|x| x.domain == domain && x.identity == identity);
        let rank = x.map(|x| x.rank);
        let l = Leader {
            name: x.map_or(identity.clone(), |x| x.name.clone()),
            identity,
            rank,
            followers,
        };
        match r.leaders.iter_mut().find(|w| w.0 == domain) {
            None => r.leaders.push((domain, l)),
            Some(w) => {
                let (n, was) = (l.followers.len(), w.1.followers.len());
                let at = |r: Option<usize>| r.unwrap_or(usize::MAX);
                if n > was || (n == was && at(rank) < at(w.1.rank)) {
                    w.1 = l;
                }
            }
        }
    }
    let mut serving: Vec<(u8, Leader)> = Vec::new();
    for x in &r.ranked {
        let Some(k) = &x.engine else { continue };
        if r.leader(x.domain).is_some() || serving.iter().any(|s| s.0 == x.domain) {
            continue;
        }
        let leads = engines
            .iter()
            .find(|p| &p.id == k)
            .and_then(|p| p.clock.as_ref())
            .is_some_and(|c| c.clock.role == role::LEADING);
        if leads {
            serving.push((
                x.domain,
                Leader {
                    identity: x.identity.clone(),
                    name: x.name.clone(),
                    rank: Some(x.rank),
                    followers: Vec::new(),
                },
            ));
        }
    }
    r.leaders.extend(serving);
    r.total = r.ranked.first().map_or(0, |x| r.total_of(x.domain));
    r
}

/// Why a clock that serves, or that an engine follows, is a rival: words for its warning
/// (page.mjs `rivalWarning`).
fn rival_warning(leader: &Leader, domain: u8) -> String {
    let n = leader.followers.len();
    let followed = if n > 0 {
        format!(
            "{} follow{} {}",
            leader.followers.join(", "),
            if n == 1 { "s" } else { "" },
            leader.name
        )
    } else {
        format!("{} leads", leader.name)
    };
    let rank = leader
        .rank
        .map_or(String::new(), |r| format!(" (rank {r})"));
    format!("A second master in domain {domain}: {followed}{rank}, the grandmaster, while this clock serves too, or is followed by another engine. Most often one of the two does not hear the other: a firewall that does not let PTP (UDP 319 and 320) in does this. During a handover it lasts a moment.")
}

/// The leader of the clock's domain when that is another clock than this one, which serves.
fn rival<'a>(c: &ClockEntry, r: &'a ClockRanking) -> Option<&'a Leader> {
    r.leader(c.domain).filter(|l| {
        c.role == role::LEADING
            && c.known & known::OWN_IDENTITY != 0
            && l.identity != c.own_identity
    })
}

/// A clock in one row (page.mjs `clockSummary`): its state in one word (Leader, Rival,
/// Follower, Locking, Free-run, Idle) or a dash, its offset, its rank "n/total" in its domain,
/// and its warnings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ClockSummary {
    pub state: String,
    pub offset: String,
    pub rank: String,
    pub warning: String,
}

/// Engine `d`'s clock in one row (page.mjs `clockSummary`). Leader is the domain's
/// grandmaster as the engines follow it: an engine that serves while the others follow
/// another clock is a Rival, a second master, with a warning.
pub fn clock_summary(d: &Device, r: &ClockRanking) -> ClockSummary {
    let Some(dc) = running(d) else {
        return ClockSummary {
            state: NONE.into(),
            offset: NONE.into(),
            rank: NONE.into(),
            warning: String::new(),
        };
    };
    let c = &dc.clock;
    let mut warnings: Vec<String> = r.warnings_of(&d.id).cloned().collect();
    let rank = r.by_engine(&d.id);
    let mut state = match clock_state_word(dc) {
        "" => NONE,
        s => s,
    };
    if c.role == role::LEADING {
        if let Some(l) = rival(c, r) {
            state = "Rival";
            warnings.push(rival_warning(l, c.domain));
        } else if rank.is_some_and(|n| n != 1) {
            if let Some(best) = r.ranked.iter().find(|x| x.domain == c.domain) {
                warnings.push(format!(
                    "It leads, but {} ranks above it (rank 1).",
                    best.name
                ));
            }
        }
    }
    let offset = if c.role == role::FOLLOWING && c.known & known::OFFSET != 0 {
        format_ns(c.offset_ns, true)
    } else {
        NONE.into()
    };
    ClockSummary {
        state: state.into(),
        offset,
        rank: rank.map_or(NONE.into(), |n| format!("{n}/{}", r.total_of(c.domain))),
        warning: warnings.join(" "),
    }
}

/// Engine `d`'s clock role and rank, as rows to add under its clock (page.mjs
/// `clockRankRows`): the role kept (and the priority1 in force, if its clock has not taken the
/// role yet), its rank among the clocks seen, its true quality, and any warning.
pub fn clock_rank_rows(d: &Device, r: &ClockRanking) -> Vec<Row> {
    let Some(dc) = running(d) else {
        return Vec::new();
    };
    let c = &dc.clock;
    let own = c.known & known::OWN_DATASET != 0;
    let mut role_text = match clock_role(Some(dc)) {
        "primary" => "pinned primary",
        "backup" => "pinned backup",
        _ => "automatic (by quality)",
    }
    .to_string();
    if own && c.own_priority1 != dc.priority1 {
        role_text += &format!("; its clock still announces priority1 {}: the role is taken once its clock has locked, or, on an engine that cannot change a running clock, when its clock next starts (when no send or stream holds it, or when the engine restarts)", c.own_priority1);
    }
    let mut rows = vec![
        row("Role", role_text),
        row(
            "Rank",
            r.by_engine(&d.id).map_or(
                "unknown (its clock only follows, or has not said its own)".to_string(),
                |n| {
                    format!(
                        "{n} of {} clocks seen in domain {}",
                        r.total_of(c.domain),
                        c.domain
                    )
                },
            ),
        ),
        row(
            "Quality",
            if own {
                format!(
                    "class {}, accuracy {}, variance {} (priority1 {}, priority2 {})",
                    c.own_class,
                    hex(c.own_accuracy.into(), 2),
                    hex(c.own_variance, 4),
                    c.own_priority1,
                    c.own_priority2
                )
            } else {
                U.into()
            },
        ),
    ];
    for w in r.warnings_of(&d.id) {
        rows.push(row("Warning", w.as_str()));
    }
    if let Some(l) = rival(c, r) {
        rows.push(row("Warning", rival_warning(l, c.domain)));
    }
    rows
}

/// A computer's clock health (GetHealth), as rows to add under its clock (page.mjs
/// `clockHealthRows`): the path delay now, the jitter's range over the last minute, and the
/// leader's changes since the engine started.
pub fn clock_health_rows(
    health: Option<&HealthEntry>,
    reachable: bool,
    reported: bool,
) -> Vec<Row> {
    let u = if reported {
        U
    } else {
        "unknown (not reported by this engine)"
    };
    let (delay, jitter, changes) = match health {
        Some(h) if reachable && reported => (
            if h.known & 1 != 0 {
                format_ns(h.path_delay_ns, false)
            } else {
                u.into()
            },
            if h.known & 4 != 0 {
                format!(
                    "{} to {}",
                    format_ns(h.jitter_min_ns, false),
                    format_ns(h.jitter_max_ns, false)
                )
            } else {
                u.into()
            },
            h.leader_changes.to_string(),
        ),
        _ => (u.into(), u.into(), u.into()),
    };
    vec![
        row("Path delay", delay),
        row("Jitter, last minute", jitter),
        row("Leader changes", changes),
    ]
}

/// The clock's last points (GetClockHistory), summed up as rows; none when there are none, or
/// no clock ran in them (page.mjs `clockHistoryRows`).
pub fn clock_history_rows(points: &[ClockPointEntry]) -> Vec<Row> {
    if !points.iter().any(|x| x.role != role::NONE) {
        return Vec::new();
    }
    let n = points.len();
    let range = |bit: u16, field: fn(&ClockPointEntry) -> i64| {
        let mut span: Option<(i64, i64)> = None;
        for x in points.iter().filter(|x| x.known & bit != 0) {
            let v = field(x);
            span = Some(span.map_or((v, v), |(lo, hi)| (lo.min(v), hi.max(v))));
        }
        span.map_or(NONE.to_string(), |(lo, hi)| {
            format!("{} to {}", format_ns(lo, false), format_ns(hi, false))
        })
    };
    let locked = points.iter().filter(|x| x.locked).count();
    vec![
        row(format!("Last {n} s"), format!("locked {locked} s of {n}")),
        row(
            format!("Path delay, last {n} s"),
            range(2, |x| x.path_delay_ns),
        ),
        row(format!("Jitter, last {n} s"), range(4, |x| x.jitter_ns)),
    ]
}

/// One engine's clock in the Clocks tab (page.mjs `buildView`'s clocks): its key and name,
/// whether its clock can be set, the role kept, its row, and its rows of detail.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ClockItem {
    pub key: String,
    pub name: String,
    pub settable: bool,
    pub role: &'static str,
    pub summary: ClockSummary,
    pub rows: Vec<Row>,
}

/// The health rows of a device with the engine object; none for one without (page.mjs's
/// `p.hasEngine === false ? [] : clockHealthRows(...)`).
fn health_rows(d: &Device) -> Vec<Row> {
    if d.has_engine == Some(false) {
        return Vec::new();
    }
    clock_health_rows(d.health.as_ref(), d.reachable, d.reported("health"))
}

/// Its clock can be set: read, and on a device with the engine object.
fn clock_settable(d: &Device) -> bool {
    d.clock.is_some() && d.has_engine != Some(false)
}

/// The Clocks tab's engines, by name (page.mjs `buildView`'s clocks, without the clocks no
/// engine is, which are the page's `otherClockItem`s).
pub fn clocks(devices: &[Device]) -> Vec<ClockItem> {
    let list = engines(devices);
    let r = clock_ranking(&list);
    let mut out = Vec::new();
    for d in list.iter().copied() {
        let mut rows = clock_rows(
            d.clock.as_ref().map(|c| &c.clock),
            d.reachable,
            d.reported("clock"),
        );
        rows.append(&mut clock_rank_rows(d, &r));
        rows.append(&mut health_rows(d));
        out.push(ClockItem {
            key: d.id.clone(),
            name: d.shown_name(),
            settable: d.reachable && clock_settable(d),
            role: clock_role(d.clock.as_ref()),
            summary: clock_summary(d, &r),
            rows,
        });
    }
    out
}

/// The device page's clock (page.mjs `engineDetail`'s `clock`): whether a person may set it
/// (an admin, on a clock read of a device with the engine object), the role kept, and its rows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PageClock {
    pub settable: bool,
    pub role: &'static str,
    pub rows: Vec<Row>,
}

/// Engine `d`'s clock for its page, ranked among `devices`' engines in their order (as
/// `engineDetail` ranks them); `can_administer` from its access.
pub fn page_clock(d: &Device, devices: &[Device], can_administer: bool) -> PageClock {
    let list: Vec<&Device> = devices.iter().filter(|x| x.is_engine()).collect();
    let r = clock_ranking(&list);
    let mut rows = clock_rows(
        d.clock.as_ref().map(|c| &c.clock),
        d.reachable,
        d.reported("clock"),
    );
    // The role is the select above the rows: its row only when it says more (not taken yet).
    let mut rank = clock_rank_rows(d, &r);
    rank.retain(|x| x.label != "Role" || x.value.contains(';'));
    rows.append(&mut rank);
    if let Some(c) = running(d) {
        rows.push(row("Domain", c.clock.domain.to_string()));
        rows.push(row("Priority2", c.priority2.to_string()));
        rows.push(row("Never lead", if c.never_lead { "yes" } else { "no" }));
    }
    rows.append(&mut health_rows(d));
    rows.append(&mut clock_history_rows(&d.clock_history));
    PageClock {
        settable: can_administer && clock_settable(d),
        role: clock_role(d.clock.as_ref()),
        rows,
    }
}

#[cfg(test)]
mod tests;
