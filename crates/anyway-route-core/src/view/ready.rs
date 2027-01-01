// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! "Ready for the show?": one answer from what every device says, its own checks (AnywayDevice
//! GetChecks) among it. A false "Ready" is the worst fault, so whatever nobody looked at, could not be
//! read or is too old is a thing not checked, and "Ready" stands alone only when there is none.

use anyway_control_face::numbers::{caps, check, check_result as is, clock_role, dante_carrier};
use anyway_control_face::numbers::{dante_line, fine, limits};
use anyway_control_face::wire::{CheckEntry, SetEntry};

use super::status::{fine_words, send_text, window_rises};
use super::trace::push_once as once;
use super::{address_host, display_name, is_to_phone, same_device, sends_of, subscriptions_of};
use super::{Device, Sub};
use crate::health::AlertKind;

/// The counts must have been followed for this long before "no late packets" is said.
const COUNTED_MS: u64 = 10_000;

/// A device's answer to GetChecks. One that was not asked, or gave no answer, has none.
#[derive(Clone, Debug)]
pub enum Checks {
    /// Its version has no such member.
    TooOld,
    /// What it answered, this many seconds ago.
    Said(Vec<CheckEntry>, u32),
}

/// One thing that is not good, or that nobody looked at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// As `numbers::check_result`: 3 stands against "Ready", 2 is a warning, 0 was not checked.
    pub level: u8,
    /// Whom it is about, each once; none: the system.
    pub devices: Vec<String>,
    /// What it is, then what to do where there is something.
    pub fact: String,
}

/// The answer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ready {
    pub lines: Vec<Line>,
    /// The devices that were read.
    pub seen: Vec<String>,
    /// The Dante devices found: no device says what they play.
    pub dante: Vec<String>,
}

impl Ready {
    /// A fact (`about`, then `what`) that several devices share is one line.
    #[inline(never)]
    fn add(&mut self, level: u8, device: &str, about: &str, what: &str) {
        let fact = [about, what].concat();
        let mut lines = self.lines.iter_mut();
        match lines.find(|l| l.level == level && l.fact == fact) {
            Some(l) => once(&mut l.devices, device),
            None => self.lines.push(Line {
                level,
                devices: vec![device.into()],
                fact,
            }),
        }
    }

    pub fn count(&self, level: u8) -> usize {
        self.lines.iter().filter(|l| l.level == level).count()
    }

    /// The answer in one line.
    pub fn verdict(&self) -> String {
        let fails = self.count(is::FAIL);
        let (head, n, one, end) = match self.count(is::NOT_CHECKED) {
            _ if fails > 0 => ("Not ready: ", fails, " thing", ""),
            0 => ("Ready: ", self.seen.len(), " device", " seen"),
            n => ("Ready, ", n, " thing", " not checked"),
        };
        let warnings = match self.count(is::WARN) {
            0 => String::new(),
            n => [", warnings: ", &n.to_string()].concat(),
        };
        let s = if n == 1 { "" } else { "s" };
        [head, &n.to_string(), one, s, end, &warnings].concat()
    }

    /// For a screen: the answer, the devices seen and the Dante devices, a line each; then the lines,
    /// the worst first, each its level, its devices and its fact, with tabs between.
    pub fn text(&self) -> String {
        let mut out = String::new();
        let mut put = |s: &str, end: char| {
            // A name from the network may hold anything.
            out.extend(s.chars().map(|c| if c.is_control() { ' ' } else { c }));
            out.push(end);
        };
        put(&self.verdict(), '\n');
        put(&self.seen.join(", "), '\n');
        put(&self.dante.join(", "), '\n');
        for (level, digit) in [(is::FAIL, "3"), (is::NOT_CHECKED, "0"), (is::WARN, "2")] {
            for l in self.lines.iter().filter(|l| l.level == level) {
                put(digit, '\t');
                put(&l.devices.join(", "), '\t');
                put(&l.fact, '\n');
            }
        }
        out
    }
}

/// A check's name, where nothing came of it.
fn kind_word(kind: u16) -> &'static str {
    const WORDS: [&str; 8] = [
        "Multicast: ",
        "IGMP querier: ",
        "Cable: ",
        "PTP clock: ",
        "Sound: ",
        "Patch file: ",
        "Discovery: ",
        "Message address: ",
    ];
    let at = usize::from(kind.wrapping_sub(check::MULTICAST));
    WORDS.get(at).copied().unwrap_or("Check: ")
}

const NOT_CHECKED: &str = "not checked";
const NOT_READ: &str = "not read";

/// The answer from `devices`, those `lost` (known once and not listed any more), `checks` (by
/// [`Device::id`]), how many changes wait for TAKE, and the set
/// the show is kept in, whose devices must all be there.
pub fn ready(
    devices: &[Device],
    lost: &[&str],
    checks: &[(String, Checks)],
    waiting: usize,
    set: Option<&SetEntry>,
) -> Ready {
    let mut out = Ready::default();
    let (mut leaders, mut versions) = (Vec::new(), Vec::new());
    let mut read: Vec<&Device> = Vec::new();
    // Alone in the system, an engine has nobody to follow.
    let alone = match devices.iter().filter(|d| d.is_engine()).count() {
        1 => is::WARN,
        _ => is::FAIL,
    };
    for name in lost {
        out.add(is::FAIL, name, "Not reachable", "");
    }
    for d in devices {
        let name = &display_name(&d.shown_name());
        if !d.reachable {
            out.add(is::FAIL, name, "Not reachable", "");
            continue;
        }
        if d.engine.is_none() {
            out.add(0, name, "Device: ", NOT_READ);
            continue;
        }
        // A second address of one device.
        if read.iter().any(|x| same_device(x, d)) {
            continue;
        }
        read.push(d);
        out.seen.push(name.clone());
        match d.operational {
            Some(0) => {}
            // An engine says more by its alerts, and the page does not read this of one.
            None if d.is_engine() => {}
            None => out.add(0, name, "State: ", NOT_READ),
            Some(_) => out.add(is::FAIL, name, "State: not normal", ""),
        }
        if d.is_engine() {
            match d.version.is_empty() {
                true => out.add(0, name, "Version: ", NOT_READ),
                false => once(&mut versions, &d.version),
            }
            clock(&mut out, d, name, alone, &mut leaders);
            routes(&mut out, d, name);
            dante(&mut out, d, name);
            let its = checks.iter().find(|c| c.0 == d.id);
            own_checks(&mut out, d, name, its.map(|c| &c.1));
        }
    }
    if read.is_empty() {
        out.add(is::FAIL, "", "Devices: ", NOT_READ);
    }
    // Other versions may still work together: a warning.
    let differ = [
        (is::FAIL, "PTP leaders: ", leaders),
        (is::WARN, "Versions: ", versions),
    ];
    for (level, what, all) in differ {
        if all.len() > 1 {
            out.add(level, "", what, &all.join(", "));
        }
    }
    if waiting > 0 {
        let n = waiting.to_string();
        out.add(is::FAIL, "", "Changes waiting for TAKE: ", &n);
    }
    match set {
        None => out.add(0, "", "No device list: open the set in Sets", ""),
        Some(set) => {
            for e in &set.devices {
                let its = |d: &Device| match e.device_id == [0; 16] {
                    true => e.name == d.name,
                    false => d.info.as_ref().is_some_and(|i| i.aid == e.device_id),
                };
                if !devices.iter().any(its) {
                    let name = display_name(&e.name);
                    out.add(is::FAIL, &name, "Not seen, in set ", &set.name);
                }
            }
        }
    }
    for f in devices.iter().flat_map(|d| &d.devices_found) {
        let name = &display_name(&f.name);
        if (f.caps >> caps::DANTE_FOUND) & 1 == 1 {
            once(&mut out.dante, name);
            continue;
        }
        // Found by an engine, and not one of those here.
        let here = |d: &Device| {
            let host = address_host(&d.id);
            host == address_host(&f.ws_url)
                || host == address_host(&f.address)
                || f.aid != [0; 16] && d.info.as_ref().is_some_and(|i| i.aid == f.aid)
        };
        if !devices.iter().any(here) {
            out.add(0, name, "Device: ", NOT_READ);
        }
    }
    out
}

/// What an engine says of its routes, its sends and its faults.
fn routes(out: &mut Ready, d: &Device, name: &str) {
    if d.endpoints.is_none() || d.endpoints_stale {
        out.add(0, name, "Routes: ", NOT_READ);
    }
    // A clock appliance has no engine object: its alerts come with its checks.
    let has_alerts = d.health.is_some() && d.reported("alerts");
    if !(d.device_states_read && (has_alerts || d.has_engine == Some(false))) {
        out.add(0, name, "Alerts: ", NOT_READ);
    }
    for s in &d.device_states {
        out.add(is::FAIL, name, &s.text, "");
    }
    // What is named already, and how badly: an alert about it that is no worse says the same.
    let mut named: Vec<(u32, u8)> = Vec::new();
    for s in subscriptions_of(d) {
        if s.on && !s.map.is_empty() {
            let (level, what) = route(d, &s);
            if level != is::GOOD {
                out.add(
                    level,
                    name,
                    &["Route ", &display_name(&s.name), ": "].concat(),
                    what,
                );
                named.push((s.id, level));
            }
        }
    }
    for s in sends_of(d) {
        let about = || ["Send ", &display_name(&s.name), ": "].concat();
        match s.fine {
            Some(0 | 1) => {}
            _ if is_to_phone(d, s.id) => {}
            None => out.add(0, name, &about(), NOT_READ),
            Some(f) => {
                out.add(is::FAIL, name, &about(), &send_text(f));
                named.push((s.id, is::FAIL));
            }
        }
    }
    for a in d.alerts.iter().filter(|a| a.level > 0) {
        let level = if a.level == 1 { is::WARN } else { is::FAIL };
        let told = |n: &(u32, u8)| n.0 == a.endpoint && n.1 >= level;
        let clock =
            a.kind == AlertKind::ClockUnlocked.number() && clock_told(out, name) == Some(is::FAIL);
        if !named.iter().any(told) && !clock {
            out.add(level, name, &a.text, "");
        }
    }
}

/// A route that is on: whether it plays, with no packet late and some headroom.
fn route(d: &Device, s: &Sub) -> (u8, &'static str) {
    match s.fine {
        None => return (0, NOT_READ),
        Some(fine::RECEIVING) => {}
        Some(f) => return (is::FAIL, fine_words(f).unwrap_or("state not known")),
    }
    match window_rises(&d.counter_reads).get(&s.id) {
        Some(c) if c.lost_or_late() + c.gaps + c.resyncs > 0 => {
            return (is::FAIL, "packets late or lost");
        }
        Some(c) if c.ms >= COUNTED_MS => {}
        _ => return (0, "late packets not counted yet"),
    }
    let links = d.health.iter().flat_map(|h| &h.links);
    match links.filter(|l| l.endpoint == s.id).map(|l| l.grade).next() {
        Some(is::GOOD) => (is::GOOD, ""),
        Some(g @ is::WARN..=is::FAIL) => (g, "little headroom"),
        _ => (0, "headroom not read"),
    }
}

/// Whom its clock follows, or that it follows nobody: one that is free-running is of level `alone`.
fn clock(out: &mut Ready, d: &Device, name: &str, alone: u8, leaders: &mut Vec<String>) {
    let Some(c) = d.clock.as_ref().map(|c| &c.clock) else {
        return out.add(0, name, CLOCK, NOT_READ);
    };
    let id = match c.role {
        clock_role::LEADING => &c.own_identity,
        clock_role::FOLLOWING if c.locked => &c.leader_identity,
        clock_role::FOLLOWING => return out.add(is::FAIL, name, CLOCK, "not locked"),
        clock_role::ALONE => return out.add(alone, name, CLOCK, "no leader"),
        _ => "",
    };
    match id {
        "" => out.add(0, name, CLOCK, "leader not known"),
        _ => once(
            leaders,
            &[id, " in domain ", &c.domain.to_string()].concat(),
        ),
    }
}

/// How bad what is said of this device's clock is, where something is.
fn clock_told(out: &Ready, name: &str) -> Option<u8> {
    let its = |l: &&Line| l.fact.starts_with(CLOCK) && l.devices.iter().any(|d| d == name);
    out.lines.iter().find(its).map(|l| l.level)
}

/// The lines of the clock begin with it.
const CLOCK: &str = "PTP clock: ";

/// The Dante output blocks: each is sent, and another engine can take them over.
fn dante(out: &mut Ready, d: &Device, name: &str) {
    let Some(l) = &d.dante else {
        // An engine without the member sends none.
        if d.has_engine != Some(false) && d.reported("danteBlocks") {
            out.add(0, name, "Dante blocks: ", NOT_READ);
        }
        return;
    };
    for b in &l.blocks {
        let level = match b.state {
            dante_line::SENDING | dante_line::NOT_OUR_TURN => continue,
            dante_line::UNKNOWN => 0,
            _ => is::FAIL,
        };
        out.add(level, name, "Dante block not sent: ", &b.name);
    }
    if l.total == 0 {
        return;
    }
    if l.chain.len() < 2 {
        out.add(is::WARN, name, "Dante: no spare", "");
    }
    for c in &l.chain {
        if ![dante_carrier::SENDS, dante_carrier::READY].contains(&c.state) {
            out.add(is::FAIL, &c.name, "Dante: ", "does not stand by");
        }
    }
}

/// The device's own checks: each kind there is, as new as its kind asks for.
fn own_checks(out: &mut Ready, d: &Device, name: &str, checks: Option<&Checks>) {
    let (said, ago) = match checks {
        Some(Checks::Said(said, ago)) => (said, *ago),
        Some(Checks::TooOld) => return out.add(0, name, "Own checks: update needed", ""),
        None => return out.add(0, name, "Own checks: ", NOT_READ),
    };
    for (kind, _) in check::KINDS {
        if !said.iter().any(|c| c.kind == kind) {
            out.add(0, name, kind_word(kind), NOT_CHECKED);
        }
    }
    if said.len() >= limits::CHECKS {
        out.add(0, name, "Own checks: list cut short", "");
    }
    // What an alert or the clock's own line says already is one thing, not two.
    let clock = clock_told(out, name);
    let alert = |kind: AlertKind| {
        d.alerts
            .iter()
            .any(|a| a.level > 0 && a.kind == kind.number())
    };
    for c in said {
        let result = check::result(c.kind, c.result, c.age.saturating_add(ago));
        let told = match c.kind {
            check::CLOCK => clock == Some(is::FAIL) || clock.is_some() && result != is::FAIL,
            check::SOUND => result == is::FAIL && alert(AlertKind::SoundGivenUp),
            check::FILES => result == is::FAIL && alert(AlertKind::PatchNotSaved),
            _ => false,
        };
        if result == is::GOOD || told {
            continue;
        }
        // What it says is of the result it had.
        match result == c.result && !c.text.is_empty() {
            true => out.add(result, name, &c.text, ""),
            false => out.add(result, name, kind_word(c.kind), NOT_CHECKED),
        }
    }
}

#[cfg(test)]
mod tests;
