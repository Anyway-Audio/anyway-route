// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The clocks, in words: an engine's clock as rows, its role and its rank among the clocks the
//! engines see (the best timeTransmitter clock algorithm's order), its health and its last minutes; the
//! Clocks tab's rows, one an engine; and the device page's clock (page.mjs's `clockRows`,
//! `clockRole`, `clockRanking`, `clockSummary`, `clockRankRows`, `clockHealthRows`,
//! `clockHistoryRows`, `otherClockItem`, `leaderAlarms`, `settledAlarms`, `buildView`'s clocks
//! and `engineDetail`'s clock, their words unchanged).
//!
//! Still the page's: what it keeps between draws (the leaders this browser trusts, when each
//! leader alarm was first seen), given in [`ClockOptions`].

use serde::Serialize;

use anyway_control_face::numbers::{clock_known as known, clock_role as role};
use anyway_control_face::wire::{ClockEntry, ClockPointEntry, DeviceClockEntry, HealthEntry};

use super::matrix::found_devices;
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
        role::LEADING => "leading: it serves as a PTP leader".to_string(),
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
/// `clockRole`; the rule is the core's `clock_role_word`).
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
        "not an Anyway engine: Anyway cannot set it. Set its priority1 by hand (Anyway Clock: [aes70] enabled = true in its clock.toml puts it on this page)."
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
    pub class: u8,
    pub accuracy: u8,
    pub variance: u16,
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

/// Every clock the engines see, ranked as the best timeTransmitter clock algorithm ranks them (IEEE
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
                    class: x.tuple[1] as u8,
                    accuracy: x.tuple[2] as u8,
                    variance: x.tuple[3],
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
    format!("A second leader in domain {domain}: {followed}{rank}, the grandmaster, while this clock serves too, or is followed by another engine. Most often one of the two does not hear the other: a firewall that does not let PTP (UDP 319 and 320) in does this. During a handover it lasts a moment.")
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
/// and its warnings; `alarm` when a leader alarm stands on it (said in a row under it);
/// `title`, what its state means when the word alone does not say (Idle).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ClockSummary {
    pub state: String,
    pub offset: String,
    pub rank: String,
    pub warning: String,
    pub alarm: bool,
    pub title: String,
}

/// Engine `d`'s clock in one row (page.mjs `clockSummary`). Leader is the domain's
/// grandmaster as the engines follow it: an engine that serves while the others follow
/// another clock is a Rival, a second leader, with a warning.
pub fn clock_summary(d: &Device, r: &ClockRanking) -> ClockSummary {
    let Some(dc) = running(d) else {
        return ClockSummary {
            state: NONE.into(),
            offset: NONE.into(),
            rank: NONE.into(),
            warning: String::new(),
            alarm: false,
            title: String::new(),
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
        alarm: false,
        title: if state == "Idle" {
            format!("Idle: {CLOCK_IDLE}")
        } else {
            String::new()
        },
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

/// Its clock can be set: every device that gives its clock takes a role for it (an engine, and
/// Anyway Clock, which has no engine object).
fn clock_settable(d: &Device) -> bool {
    d.clock.is_some()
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

/// A leader alarm (ER 1009 5.2 Rogue Leader, 5.14 Change Leader Priority, 6.4; F57), one per
/// domain at most, each a fail: detection only, the best clock still leads (page.mjs
/// `leaderAlarms`). `kind`: "unknown" or "priority"; `clock`: the Clocks tab's key of the clock
/// it is about (an engine's, else `clock:{identity}`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeaderAlarm {
    pub domain: u8,
    pub identity: String,
    pub kind: &'static str,
    pub text: String,
    pub clock: String,
}

impl LeaderAlarm {
    /// Its ID, as an engine's alert ID reads (engine#number#since), so that a controller's
    /// alert book forgets it alike (page.mjs `alarmId`).
    pub fn id(&self) -> String {
        format!("clocks#{}-{}-{}#0", self.kind, self.domain, self.identity)
    }
}

/// The Clocks tab's key of a clock that is no engine's.
fn other_key(identity: &str) -> String {
    format!("clock:{identity}")
}

/// The leader alarms of `engines`' domains (page.mjs `leaderAlarms`):
/// - "unknown leader": the domain's leader is not an engine, a Dante device found (`dante`,
///   their clock identities), or a clock trusted (`known`); it says why it won: by priority
///   (priority1 under 128, or over a better clock) or by quality.
/// - "leader by priority": a known leader that is no pin (an engine pinned primary or backup,
///   or a clock at priority1 1 or 2, set by hand) and wins by priority1 under 128, or by
///   priority1 over a clock of better quality (a better class, or accuracy; IEEE 1588-2019
///   9.3.4).
pub fn leader_alarms(
    engines: &[&Device],
    r: &ClockRanking,
    known: &[String],
    dante: &[String],
) -> Vec<LeaderAlarm> {
    let mut out = Vec::new();
    for (domain, leader) in &r.leaders {
        let (domain, id) = (*domain, leader.identity.as_str());
        let x = r
            .ranked
            .iter()
            .find(|x| x.domain == domain && x.identity == id);
        let engine = engines.iter().find(|p| {
            running(p).is_some_and(|c| {
                c.clock.domain == domain
                    && c.clock.known & known::OWN_IDENTITY != 0
                    && c.clock.own_identity == id
            })
        });
        let is_known =
            engine.is_some() || dante.iter().any(|d| d == id) || known.iter().any(|k| k == id);
        let alarm = |kind, text| LeaderAlarm {
            domain,
            identity: id.to_string(),
            kind,
            text,
            clock: x
                .and_then(|x| x.engine.clone())
                .unwrap_or_else(|| other_key(id)),
        };
        let Some(x) = x else {
            // Its quality is not known: only whether it is known can be said.
            if !is_known {
                out.push(alarm("unknown", format!("unknown leader {id}")));
            }
            continue;
        };
        let [p1, cls, acc, ..] = x.tuple;
        // A clock it beats on priority1 alone: of a better class, or of the same class and a
        // better accuracy. The variance is left out: it is measured, and clocks alike differ in
        // it a little.
        let better = r.ranked.iter().find(|y| {
            y.domain == domain
                && y.identity != id
                && y.tuple[0] > p1
                && (y.tuple[1] < cls || (y.tuple[1] == cls && y.tuple[2] < acc))
        });
        let by_priority = p1 < 128 || better.is_some();
        if !is_known {
            let why = if by_priority {
                format!("won by priority (priority1 {p1})")
            } else {
                format!(
                    "won by quality (class {cls}, accuracy {}, priority1 {p1})",
                    hex(acc, 2)
                )
            };
            out.push(alarm("unknown", format!("unknown leader {id}: {why}")));
            continue;
        }
        let pin = match engine {
            Some(p) => clock_role(p.clock.as_ref()) != "auto",
            None => p1 == 1 || p1 == 2,
        };
        if !by_priority || pin {
            continue;
        }
        let name = if x.engine.is_none() { id } else { &x.name };
        let why = match better {
            Some(b) => format!(
                "priority1 {p1} over {}, a better clock (class {})",
                b.name, b.tuple[1]
            ),
            None => format!("priority1 {p1}, not a pin"),
        };
        out.push(alarm(
            "priority",
            format!("leader by priority {name}: {why}"),
        ));
    }
    out
}

/// What a controller keeps between draws for the Clocks tab and the leader alarms: the clocks
/// it trusts (F61, "Trust leaders"), when each leader alarm was first seen (`seen`, by
/// [`LeaderAlarm::id`]), the time now and how long an alarm stands before it is raised (ms).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClockOptions {
    pub known: Vec<String>,
    pub seen: Vec<(String, u64)>,
    pub now: u64,
    pub settle_ms: u64,
}

/// The leader alarms raised: those that have stood `settle_ms` (a leading engine out of reach
/// for a moment, whose followers still name it, is not called an unknown leader), each with
/// when it was first seen; and `seen` as it is to be kept (one no longer raised forgotten)
/// (page.mjs `settledAlarms`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Alarms {
    pub raised: Vec<(LeaderAlarm, u64)>,
    pub seen: Vec<(String, u64)>,
}

/// The leader alarms of `devices`' engines, settled by `o`, with the ranking they come from.
pub fn alarms(devices: &[Device], o: &ClockOptions) -> (ClockRanking, Alarms) {
    let list = engines(devices);
    let r = clock_ranking(&list);
    let dante: Vec<String> = found_devices(devices, &list)
        .into_iter()
        .filter(|f| f.dante && !f.clock.is_empty())
        .map(|f| f.clock)
        .collect();
    let mut out = Alarms::default();
    for a in leader_alarms(&list, &r, &o.known, &dante) {
        let id = a.id();
        let first = o.seen.iter().find(|s| s.0 == id).map_or(o.now, |s| s.1);
        if !out.seen.iter().any(|s| s.0 == id) {
            out.seen.push((id, first));
        }
        if o.now as i128 - first as i128 >= o.settle_ms as i128 {
            out.raised.push((a, first));
        }
    }
    (r, out)
}

/// A clock the page sees but cannot set (no engine's), as an item of the Clocks tab (page.mjs
/// `otherClockItem`): named by its Dante device (`dante`, as Dante Controller names it) or
/// "Other clock {identity}"; the Leader, or a Rival to it (each is here because an engine
/// follows it); and its alarm, if one stands.
pub fn other_clock_item(
    o: &OtherClock,
    dante: &str,
    r: &ClockRanking,
    alarm: Option<&LeaderAlarm>,
) -> ClockItem {
    let rival = r.leader(o.domain).filter(|_| !o.leads);
    let rival_words = rival.map(|l| rival_warning(l, o.domain));
    let warning: Vec<&str> = [alarm.map(|a| a.text.as_str()), rival_words.as_deref()]
        .into_iter()
        .flatten()
        .collect();
    let mut rows = Vec::new();
    if let Some(a) = alarm {
        rows.push(row("Alarm", a.text.as_str()));
    }
    rows.push(row("Rank", o.rank.to_string()));
    rows.push(row(
        "Quality",
        format!(
            "class {}, accuracy {}, variance {} (priority1 {})",
            o.class,
            hex(o.accuracy.into(), 2),
            hex(o.variance, 4),
            o.priority1
        ),
    ));
    rows.push(row("Set by", o.hint.as_str()));
    if let Some(w) = &rival_words {
        rows.push(row("Warning", w.as_str()));
    }
    ClockItem {
        key: other_key(&o.identity),
        name: if dante.is_empty() {
            format!("Other clock {}", o.identity)
        } else {
            dante.to_string()
        },
        settable: false,
        role: "auto",
        summary: ClockSummary {
            state: if rival.is_some() { "Rival" } else { "Leader" }.into(),
            offset: NONE.into(),
            rank: format!("{}/{}", o.rank, o.total),
            warning: warning.join(" "),
            alarm: alarm.is_some(),
            title: String::new(),
        },
        rows,
    }
}

/// The Clocks tab (page.mjs `buildView`'s clocks): each engine's clock by name, then each clock
/// an engine follows that is no engine's; the leaders seen now, one per domain (what "Trust
/// leaders" trusts); and the leader alarms' first-seen times to keep.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClocksTab {
    pub items: Vec<ClockItem>,
    pub leaders_now: Vec<String>,
    pub seen: Vec<(String, u64)>,
    /// Each clock an engine follows, by identity, and the engines that follow it, in words (a
    /// clock view's "Followed by").
    pub followed_by: Vec<(String, String)>,
}

/// The engines that follow each clock (page.mjs `clockView`'s "Followed by"), by the rule the
/// leaders are found by (an engine reached that follows and knows its leader's identity, named
/// as shown): each identity followed, in the order first followed, with its followers in its
/// domain (the domain it is ranked in, else its first follower's), joined by ", ".
pub fn followed_by(engines: &[&Device], r: &ClockRanking) -> Vec<(String, String)> {
    let mut out: Vec<(String, u8, Vec<String>)> = Vec::new();
    for p in engines {
        let Some(c) = running(p).map(|c| &c.clock) else {
            continue;
        };
        if c.role != role::FOLLOWING || c.known & known::LEADER_IDENTITY == 0 {
            continue;
        }
        let id = &c.leader_identity;
        let domain = match out.iter().find(|x| &x.0 == id) {
            Some(x) => x.1,
            None => r
                .ranked
                .iter()
                .find(|x| &x.identity == id)
                .map_or(c.domain, |x| x.domain),
        };
        if c.domain != domain {
            continue;
        }
        match out.iter_mut().find(|x| &x.0 == id) {
            Some(x) => x.2.push(p.shown_name()),
            None => out.push((id.clone(), domain, vec![p.shown_name()])),
        }
    }
    out.into_iter().map(|x| (x.0, x.2.join(", "))).collect()
}

/// The Clocks tab of `devices`, with what the controller keeps (`o`).
pub fn clocks_tab(devices: &[Device], o: &ClockOptions) -> ClocksTab {
    let (r, a) = alarms(devices, o);
    let found = found_devices(devices, &engines(devices));
    let mut items = clocks(devices);
    for x in r.others() {
        // The last Dante device found with this clock, named.
        let dante = found
            .iter()
            .rev()
            .find(|f| f.dante && f.clock == x.identity && !f.name.is_empty())
            .map_or("", |f| f.name.as_str());
        let alarm = a
            .raised
            .iter()
            .map(|(a, _)| a)
            .find(|a| a.domain == x.domain && a.identity == x.identity);
        items.push(other_clock_item(&x, dante, &r, alarm));
    }
    ClocksTab {
        items,
        leaders_now: r.leaders.iter().map(|l| l.1.identity.clone()).collect(),
        seen: a.seen,
        followed_by: followed_by(&engines(devices), &r),
    }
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
