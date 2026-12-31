// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The apps' clock page: whether everyone keeps one time, who gives it, who follows it and how
//! far off, and who does not say. For a person who knows sound and no PTP; the routing page's
//! Clocks tab ([`super::clocks`]) has the numbers.
//!
//! It says what the devices say and nothing more. A device is "Locked" only while it says so and
//! raises no alert that it is not; one that does not say is not wrong; how good a clock is, is
//! what that clock says of itself, never this page's promise.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use anyway_control_face::numbers::{caps, clock_known as known, clock_role as role};
use anyway_control_face::wire::ClockEntry;

use super::clocks::{clock_ranking, clock_role, ClockRanking};
use super::{dante_found, display_name, engines, Device};
use crate::health::AlertKind;
use crate::words::fill;
use crate::words::screen as say;

/// A device in a section of the page.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    /// The device's id, to open its page.
    pub id: String,
    pub name: String,
    /// "Locked", or what it does instead; "" where the heading says it all.
    pub state: String,
    /// How far off it is, as it says itself: "41 µs", or a word that it does not say. "" where
    /// there is nothing to be off from.
    pub off: String,
    /// It is not in step: drawn in the colour of a fault.
    pub problem: bool,
}

/// A clock that leads, with those that follow it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Leading {
    /// The device's id, to open its page; None for a clock that is no device here.
    pub id: Option<String>,
    pub name: String,
    /// What it is and how good, as it says itself: whole sentences, drawn in one line.
    pub said: Vec<String>,
    /// "Domain 3", where more than one clock leads; else "".
    pub domain: String,
    pub follow: Vec<Row>,
}

/// The page's headings, in capitals where the design has them so.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Headings {
    pub page: String,
    pub leads: String,
    pub follow: String,
    pub off: String,
    pub alone: String,
    pub idle: String,
    pub silent: String,
}

/// The whole page, from the top.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockPage {
    pub headings: Headings,
    /// Whether all is well, in one sentence: the worst first. No more than is known: "Everyone"
    /// only where every device that has a clock says so now.
    pub title: String,
    /// What it means, then what else is wrong; a line each.
    pub lines: Vec<String>,
    /// Nothing is wrong, as far as the devices say.
    pub ok: bool,
    /// One clock, or, which is a fault, several.
    pub clocks: Vec<Leading>,
    /// Those that run on their own time.
    pub alone: Vec<Row>,
    /// Those that run no clock now.
    pub idle: Vec<Row>,
    pub silent: Vec<Row>,
    /// At the foot, about the app itself; "" for none.
    pub note: String,
}

/// A clock that leads, as it is put together.
struct Group {
    /// Its identity; "" for the clocks, one or several, that their followers do not name.
    identity: String,
    domains: BTreeSet<u8>,
    /// The engine it is.
    engine: Option<(String, String)>,
    followers: Vec<(Row, Option<u64>)>,
}

/// An identity or a device ID's first eight bytes, to compare.
fn bare(identity: &str) -> String {
    let digits = identity.chars().filter(char::is_ascii_hexdigit);
    digits.map(|c| c.to_ascii_lowercase()).collect()
}

/// Whether `a` and `b` are one identity, however each writes it.
fn is_same(a: &str, b: &str) -> bool {
    let unsaid = |x: &str| x.is_empty() || x.starts_with(UNSAID);
    a == b || (!unsaid(a) && !unsaid(b) && bare(a) == bare(b))
}

/// How far off, whole: "850 ns", "41 µs", "12 ms", "3 s". No fraction, so nothing in it depends on
/// the reader's language.
fn off_by(ns: u64) -> String {
    let half_up = |unit: u64| ns.saturating_add(unit / 2) / unit;
    match ns {
        0..1_000 => format!("{ns} ns"),
        1_000..9_999_500 => format!("{} µs", half_up(1_000)),
        9_999_500..9_999_500_000 => format!("{} ms", half_up(1_000_000)),
        _ => format!("{} s", half_up(1_000_000_000)),
    }
}

/// PTP's clockAccuracy as a time (IEEE 1588-2019 7.6.2.6); None where it says nothing.
fn accuracy(code: u8) -> Option<&'static str> {
    const FROM_25_NS: [&str; 17] = [
        "25 ns", "100 ns", "250 ns", "1 µs", "2.5 µs", "10 µs", "25 µs", "100 µs", "250 µs",
        "1 ms", "2.5 ms", "10 ms", "25 ms", "100 ms", "250 ms", "1 s", "10 s",
    ];
    let at = usize::from(code.checked_sub(0x20)?);
    FROM_25_NS.get(at).copied()
}

/// What a clock says of itself, in sentences.
/// `all`: every device says how good its clock is, or needs not.
fn said_of(g: &Group, devices: &[Device], r: &ClockRanking, all: bool) -> Vec<String> {
    let its = |x: &&super::clocks::Ranked| {
        is_same(&x.identity, &g.identity) && g.domains.contains(&x.domain)
    };
    let Some(x) = r.ranked.iter().find(its) else {
        return vec![say::APP_CLOCK_NOT_TOLD.to_string()];
    };
    let [_, class, precise, _, _] = x.tuple;
    let mut said = vec![match class {
        6 | 13 => say::APP_CLOCK_REFERENCE.to_string(),
        7 | 14 | 52 | 58 | 187 | 193 => say::APP_CLOCK_REFERENCE_LOST.to_string(),
        // The Clocks tab has the number.
        _ => say::APP_CLOCK_SOURCE_UNSAID.to_string(),
    }];
    if let Some(within) = u8::try_from(precise).ok().and_then(accuracy) {
        said.push(fill(say::APP_CLOCK_ACCURACY, &[("within", within)]));
    }
    // By what each says of its quality alone: one that was set to lead need not be the best.
    let quality = |t: &[u16; 5]| (t[1], t[2], t[3]);
    let mut others = r
        .ranked
        .iter()
        .filter(|o| o.domain == x.domain && !is_same(&o.identity, &x.identity));
    let mut some = false;
    let best = others.all(|o| {
        some = true;
        quality(&x.tuple) <= quality(&o.tuple)
    });
    let engine = g
        .engine
        .as_ref()
        .and_then(|e| devices.iter().find(|d| d.id == e.0));
    if engine.is_some_and(|d| clock_role(d.clock.as_ref()) != "auto") {
        said.push(say::APP_CLOCK_SET.to_string());
    } else if best && some {
        let best = if all {
            say::APP_CLOCK_BEST
        } else {
            say::APP_CLOCK_BEST_SAID
        };
        said.push(best.to_string());
    }
    said
}

/// The name of the clock `identity`: an engine's, a Dante device's that an engine has found, or
/// what it is numbered.
fn name_of(identity: &str, devices: &[Device]) -> (Option<String>, String) {
    if identity.is_empty() || identity.starts_with(UNSAID) {
        return (None, say::APP_CLOCK_UNNAMED.to_string());
    }
    let own = |d: &&Device| {
        let clock = d.clock.as_ref().map(|c| &c.clock);
        clock.is_some_and(|c| {
            c.known & known::OWN_IDENTITY != 0 && is_same(&c.own_identity, identity)
        })
    };
    if let Some(d) = devices.iter().find(own) {
        return (Some(d.id.clone()), display_name(&d.shown_name()));
    }
    let wanted = bare(identity);
    let found = devices.iter().flat_map(|d| &d.devices_found);
    let mut dante = found.filter(|f| (f.caps >> caps::DANTE_FOUND) & 1 == 1);
    let its = |aid: &[u8; 16]| crate::ident::hex(aid)[..16].eq_ignore_ascii_case(&wanted);
    if let Some(f) = dante.find(|f| f.aid != [0; 16] && its(&f.aid)) {
        let id = super::dante_key(super::address_host(&f.address));
        return (Some(id), display_name(&f.name));
    }
    (
        None,
        fill(say::APP_CLOCK_NUMBERED, &[("identity", identity)]),
    )
}

/// The clock page of `devices`. `quiet`: whether a device that is connected does not answer now,
/// so that what is known of it is old. `phone`: the app plays by itself, and needs no clock.
pub fn clock_page(devices: &[Device], quiet: impl Fn(&str) -> bool, phone: bool) -> ClockPage {
    let mut groups: Vec<Group> = Vec::new();
    let (mut alone, mut idle, mut silent) = (Vec::new(), Vec::new(), Vec::new());
    // Followers that are locked and do not say to which clock, or are not locked to such a one.
    let mut unnamed: Vec<(Row, Option<u64>)> = Vec::new();
    // Those that say nothing of their clocks now, by why, and those that do.
    let (mut unanswered, mut mute, mut says) = (Vec::new(), Vec::new(), Vec::new());
    let mut leaders = 0usize;
    let list = engines(devices);
    let others = devices.iter().filter(|d| d.engine != Some(true));
    for d in list.into_iter().chain(others) {
        let mut row = Row {
            id: d.id.clone(),
            name: display_name(&d.shown_name()),
            ..Row::default()
        };
        let there = d.reachable && !quiet(&d.id);
        let clock = d.clock.as_ref().map(|c| &c.clock).filter(|_| there);
        let Some(c) = clock.filter(|c| c.role <= role::ALONE) else {
            let its = if there { &mut mute } else { &mut unanswered };
            its.push(row.name.clone());
            row.state = match there {
                true => say::APP_CLOCK_NOT_SAID,
                false => say::APP_CLOCK_NO_ANSWER,
            }
            .to_string();
            silent.push(row);
            continue;
        };
        says.push(d);
        match c.role {
            role::LEADING => {
                let identity = own_identity(c, &d.id);
                let g = group(&mut groups, &identity, c.domain);
                g.engine = Some((d.id.clone(), row.name));
                leaders += 1;
            }
            role::FOLLOWING => {
                let off = (c.known & known::OFFSET != 0).then(|| c.offset_ns.unsigned_abs());
                let unlocked = AlertKind::ClockUnlocked.number();
                let sure = c.locked && !d.alerts.iter().any(|a| a.kind == unlocked);
                let named = c.known & known::LEADER_IDENTITY != 0 && !c.leader_identity.is_empty();
                row.problem = !sure;
                row.state = match (sure, named) {
                    (true, true) => say::APP_CLOCK_LOCKED,
                    (true, false) => say::APP_CLOCK_LOCKED_UNNAMED,
                    (false, _) => say::APP_CLOCK_UNLOCKED,
                }
                .to_string();
                row.off = off.map_or_else(|| say::APP_CLOCK_OFF_UNKNOWN.to_string(), off_by);
                match named {
                    true => group(&mut groups, &c.leader_identity, c.domain)
                        .followers
                        .push((row, off)),
                    false => unnamed.push((row, off)),
                }
            }
            role::ALONE => {
                (row.state, row.problem) = (say::APP_CLOCK_ALONE.to_string(), true);
                alone.push(row);
            }
            _ => idle.push(row),
        }
    }
    let ranking = clock_ranking(&says);
    // One that leads and does not say as which clock may be the one that others there follow and
    // that is no device here: not another for certain.
    let shares = |g: &Group, o: &Group| !std::ptr::eq(o, g) && !o.domains.is_disjoint(&g.domains);
    let may_be = |g: &Group| {
        let its = |o: &Group| o.engine.is_none() && shares(g, o);
        g.identity.starts_with(UNSAID) && groups.iter().any(its)
    };
    let mut unsaid = Vec::new();
    let mut certain = Vec::new();
    for g in &groups {
        match &g.engine {
            Some((_, name)) if may_be(g) => unsaid.push(name.clone()),
            _ => certain.push(g),
        }
    }
    let several = certain.len() > 1;
    // Two in one domain: only one may lead there.
    let rivals = |g: &&&Group| certain.iter().any(|o| shares(g, o));
    let rivals = certain.iter().filter(rivals).count();
    let several_there = certain.len();
    drop(certain);
    // Whoever is locked to a clock not named is with none of them: that is not known.
    let unnamed_ones: Vec<String> = unnamed.iter().map(|(row, _)| row.name.clone()).collect();
    if !unnamed.is_empty() {
        groups.push(Group {
            identity: String::new(),
            domains: BTreeSet::new(),
            engine: None,
            followers: unnamed,
        });
    }
    // Who is not in step, the worst first: no clock at all, then the farthest off.
    let mut out: Vec<(&Row, u64)> = Vec::new();
    if !groups.is_empty() {
        out.extend(alone.iter().map(|row| (row, u64::MAX)));
    }
    let followers = groups.iter().flat_map(|g| &g.followers);
    let unsure = followers.filter(|(row, _)| row.problem);
    out.extend(unsure.map(|(row, off)| (row, off.unwrap_or(0))));
    out.sort_by_key(|(_, off)| std::cmp::Reverse(*off));
    let count = |sentence, n: usize| fill(sentence, &[("count", &n.to_string())]);
    let mut wrong: Vec<(String, Option<&str>)> = Vec::new();
    if rivals > 0 {
        let title = count(say::APP_CLOCK_RIVALS, rivals);
        wrong.push((title, Some(say::APP_CLOCK_RIVALS_LINE)));
    } else if several {
        let title = count(say::APP_CLOCK_SEVERAL, several_there);
        wrong.push((title, Some(say::APP_CLOCK_SEVERAL_LINE)));
    }
    if let Some((worst, _)) = out.first() {
        let more = (out.len() - 1).to_string();
        let places = [("device", worst.name.as_str()), ("count", &more)];
        let title = match out.len() {
            1 => say::APP_CLOCK_OUT_ONE,
            _ => say::APP_CLOCK_OUT_MORE,
        };
        wrong.push((fill(title, &places), None));
    }
    // A Dante device that leads is there already.
    let leading: Vec<String> = groups
        .iter()
        .filter(|g| g.engine.is_none())
        .filter_map(|g| name_of(&g.identity, devices).0)
        .collect();
    for d in dante_found(devices) {
        if leading.contains(&d.id) {
            continue;
        }
        let name = display_name(&d.name);
        mute.push(name.clone());
        silent.push(Row {
            name,
            id: d.id,
            state: say::APP_CLOCK_DANTE.to_string(),
            ..Row::default()
        });
    }
    // Those of which something is not known, and what.
    let known = unanswered.is_empty() && mute.is_empty();
    let sentences = [
        (&unanswered, say::APP_CLOCK_AWAY_ONE, say::APP_CLOCK_AWAY),
        (&mute, say::APP_CLOCK_MUTE_ONE, say::APP_CLOCK_MUTE),
        (
            &unnamed_ones,
            say::APP_CLOCK_WHOSE_ONE,
            say::APP_CLOCK_WHOSE,
        ),
        (&unsaid, say::APP_CLOCK_WHICH_ONE, say::APP_CLOCK_WHICH),
    ];
    if groups.is_empty() && !alone.is_empty() {
        wrong.push(match known {
            true => (
                say::APP_CLOCK_NOBODY.into(),
                Some(say::APP_CLOCK_NOBODY_LINE),
            ),
            // Somebody else may lead: only what these say.
            false => {
                let names: Vec<String> = alone.iter().map(|row| row.name.clone()).collect();
                let title = named(&names, say::APP_CLOCK_HEARS_ONE, say::APP_CLOCK_HEARS);
                (title.unwrap_or_default(), None)
            }
        });
    }
    let ok = wrong.is_empty() && !says.is_empty();
    // In step for certain: each that leads, and each that is locked to a clock it names.
    let followers: usize = groups
        .iter()
        .filter(|g| !g.identity.is_empty())
        .map(|g| g.followers.len())
        .sum();
    let in_step = followers + leaders - unsaid.len();
    // Those that never report are not counted: they are not out of step, they do not say.
    let of = followers + leaders + unnamed_ones.len() + unanswered.len();
    // Every one that reports is locked and answers; the rest only do not report.
    let reporting = unnamed_ones.is_empty() && unsaid.is_empty() && unanswered.is_empty();
    let everyone = known && unnamed_ones.is_empty() && unsaid.is_empty();
    let mut clocks: Vec<Leading> = Vec::new();
    for g in groups {
        let (id, name) = match &g.engine {
            Some((id, name)) => (Some(id.clone()), name.clone()),
            None => name_of(&g.identity, devices),
        };
        let domains = g.domains.iter().map(u8::to_string).collect::<Vec<_>>();
        clocks.push(Leading {
            id,
            name,
            said: said_of(&g, devices, &ranking, everyone),
            domain: match several && !domains.is_empty() {
                true => fill(say::APP_CLOCK_DOMAIN, &[("domain", &domains.join(", "))]),
                false => String::new(),
            },
            follow: g.followers.into_iter().map(|(row, _)| row).collect(),
        });
    }
    // The one most follow first, those of a clock not named last.
    let last = usize::from(!unnamed_ones.is_empty());
    let named_ones = clocks.len() - last;
    clocks[..named_ones].sort_by_key(|c| std::cmp::Reverse(c.follow.len()));
    let (title, mut lines) = if wrong.is_empty() {
        let title = match clocks[..named_ones].first() {
            Some(_) if followers > 0 && everyone => say::APP_CLOCK_IN_STEP.to_string(),
            Some(_) if followers > 0 && reporting && in_step == 1 => {
                say::APP_CLOCK_REPORT_ONE_IN_STEP.to_string()
            }
            Some(_) if followers > 0 && reporting => count(say::APP_CLOCK_REPORT_IN_STEP, in_step),
            Some(_) if followers > 0 => fill(
                say::APP_CLOCK_SOME_IN_STEP,
                &[("count", &in_step.to_string()), ("all", &of.to_string())],
            ),
            Some(c) if everyone => fill(say::APP_CLOCK_ONLY, &[("device", &c.name)]),
            Some(c) => fill(say::APP_CLOCK_LEADER, &[("device", &c.name)]),
            None if says.is_empty() => say::APP_CLOCK_NOTHING.to_string(),
            None if !unnamed_ones.is_empty() => say::APP_CLOCK_NOBODY_NAMED.to_string(),
            None if known => say::APP_CLOCK_NONE_RUNS.to_string(),
            None => say::APP_CLOCK_NONE_KNOWN.to_string(),
        };
        // Only where each of them names it.
        let all = followers > 0 && everyone && idle.is_empty();
        let all = clocks.first().filter(|_| all);
        let line = |c: &Leading| fill(say::APP_CLOCK_ALL_FOLLOW, &[("leader", &c.name)]);
        (title, all.map(line).into_iter().collect())
    } else {
        let mut wrong = wrong.into_iter();
        let (title, why) = wrong.next().unwrap_or_default();
        let mut lines: Vec<String> = why.map(str::to_string).into_iter().collect();
        lines.extend(wrong.map(|w| w.0));
        (title, lines)
    };
    let who = sentences.into_iter();
    lines.extend(who.filter_map(|(names, one, more)| named(names, one, more)));
    ClockPage {
        headings: Headings {
            page: say::APP_CLOCK.into(),
            leads: say::APP_CLOCK_LEADS.into(),
            follow: say::APP_CLOCK_FOLLOW.into(),
            off: say::APP_CLOCK_OFF.into(),
            alone: say::APP_CLOCK_ON_THEIR_OWN.into(),
            idle: say::APP_CLOCK_IDLE.into(),
            silent: say::APP_CLOCK_SILENT.into(),
        },
        title,
        lines,
        ok,
        clocks,
        alone,
        idle,
        silent,
        note: match phone {
            true => say::APP_CLOCK_PHONE.to_string(),
            false => String::new(),
        },
    }
}

/// `one` about the only one of `names`, or `more` about the first and how many others; None for
/// nobody.
fn named(names: &[String], one: &str, more: &str) -> Option<String> {
    let (first, rest) = names.split_first()?;
    let count = rest.len().to_string();
    let sentence = if rest.is_empty() { one } else { more };
    Some(fill(sentence, &[("device", first), ("count", &count)]))
}

/// What the identity of a clock that says none begins with here.
const UNSAID: char = '\u{1}';

/// What a clock that leads is told apart by: its identity, or, where it says none, its device.
fn own_identity(c: &ClockEntry, id: &str) -> String {
    match c.known & known::OWN_IDENTITY != 0 && !c.own_identity.is_empty() {
        true => c.own_identity.clone(),
        false => format!("{UNSAID}{id}"),
    }
}

/// The group of the clock `identity`: one clock that serves two domains is one clock.
fn group<'a>(groups: &'a mut Vec<Group>, identity: &str, domain: u8) -> &'a mut Group {
    let its = |g: &Group| is_same(&g.identity, identity);
    let at = groups.iter().position(its).unwrap_or_else(|| {
        groups.push(Group {
            identity: identity.to_string(),
            domains: BTreeSet::new(),
            engine: None,
            followers: Vec::new(),
        });
        groups.len() - 1
    });
    groups[at].domains.insert(domain);
    &mut groups[at]
}

#[cfg(test)]
mod tests;
