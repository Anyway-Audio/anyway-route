// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Saved sets of routes, for the page and the apps: a set made from what plays now ([`save`]) or
//! from an older one ([`edited`]), and what a set would change ([`compare`]). A recall plans the
//! differences in the lock ([`super::take::Take::recall`]) and nothing plays differently before
//! TAKE. The engines keep the sets whole (AnywayRoutes GetSets, GetSet, PutSet).
//!
//! What a set names and is not here is left out and said, never guessed and never made later by
//! itself. A device is found by its ID; by its name only when the set has no ID of it. A send is
//! found by its device and its own ID, then by its session, then by its name if only one stream
//! has it, which is said.

pub mod book;
pub mod panel;

use std::collections::BTreeMap;

use anyway_control_face::numbers::set_flags;
use anyway_control_face::wire::{
    SetDeviceEntry, SetEntry, SetLine, SetLineEntry, SetOutputEntry, SetSendEntry, StreamSeenEntry,
    WireTime, FORMAT,
};

use super::blocks::{is_block, port};
use super::location::Location;
use super::matrix::Matrix;
use super::take::{played_row, plays, stands, Known, Stands};
use super::trace::{cols_of, input_step, rows_of, send_of, RowAt};
use super::{display_name, readable, Device};

/// The most characters of a set's name.
pub const NAME_CHARS: usize = 64;
/// How many edits a set remembers before its own: an engine that has any of them takes it.
pub const EARLIER: usize = anyway_control_face::numbers::limits::SET_EARLIER;

/// What one output is to play: a row of the matrix, or nothing.
#[derive(Clone, Debug)]
pub struct Change {
    pub(super) device: String,
    pub(super) output: u16,
    pub(super) to: Option<RowAt>,
}

/// Who saves a set, when, and the IDs drawn for it.
#[derive(Clone, Debug, Default)]
pub struct Saving {
    pub name: String,
    pub by: String,
    pub at: WireTime,
    /// A new set's own ID; an edit of one keeps its.
    pub id: [u8; 16],
    pub edit: [u8; 16],
}

/// Which outputs a set is made of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    All,
    /// A location's key, with those inside it.
    Location(Location),
    /// A device's key.
    Device(String),
    /// What is planned in the lock, and nothing else.
    Planned,
}

/// Why `name` cannot be a set's; none when it can.
pub fn name_problem(name: &str) -> Option<&'static str> {
    if name.chars().count() > NAME_CHARS {
        return Some("a name holds at most 64 characters");
    }
    super::name_problem(name)
}

/// One output that a set would change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Differs {
    pub device: String,
    pub output: String,
    /// "Stage 1-8 · 1 Kick", or "off".
    pub to: String,
    pub now: String,
    /// The send was found by its name alone: it may be another.
    pub by_name: bool,
}

/// A set against what plays now.
#[derive(Clone, Debug, Default)]
pub struct Compared {
    pub differs: Vec<Differs>,
    /// What a recall plans: one for each of `differs`.
    pub changes: Vec<Change>,
    /// How many outputs play it already.
    pub right: usize,
    /// What cannot be recalled now, and why: an output or a whole device each.
    pub left_out: Vec<String>,
}

impl Compared {
    /// "as now", "6 differ", "1 differs, 2 not available", "2 not available".
    pub fn words(&self) -> String {
        let n = self.differs.len();
        let mut out = match n {
            0 if self.left_out.is_empty() => "as now".to_string(),
            1 => "1 differs".to_string(),
            _ => format!("{n} differ"),
        };
        if !self.left_out.is_empty() {
            let left = format!("{} not available", self.left_out.len());
            out = match n {
                0 => left,
                _ => [&out, ", ", &left].concat(),
            };
        }
        out
    }
}

fn aid_of(d: &Device) -> [u8; 16] {
    d.info.as_ref().map_or([0; 16], |i| i.aid)
}

/// The one of `all` that `is`, if only one does.
fn only<T>(all: impl Iterator<Item = T>) -> Option<T> {
    let mut all = all;
    let first = all.next()?;
    all.next().is_none().then_some(first)
}

/// Whether what `d` plays can be told.
fn is_read(d: &Device) -> bool {
    d.reachable && d.ports.is_some() && d.endpoints.is_some() && readable(d).is_ok()
}

/// The receiving devices as the matrix has them, each with its outputs in order.
fn receivers<'a>(m: &Matrix, devices: &'a [Device]) -> Vec<(&'a Device, Vec<u16>)> {
    let mut out: Vec<(&Device, Vec<u16>)> = Vec::new();
    for (_, id, output) in cols_of(m, devices) {
        let Some(d) = devices.iter().find(|d| d.id == id) else {
            continue;
        };
        match out.iter_mut().find(|x| x.0.id == id) {
            Some(x) => x.1.push(output),
            None => out.push((d, vec![output])),
        }
    }
    out
}

/// What `output` of `d` plays, as a row; none for nothing. A stream that is no row any more is
/// told by its name.
fn heard(k: &Known, rows: &[RowAt], d: &Device, output: u16) -> Option<RowAt> {
    let p = plays(k, d, output).into_iter().find(|p| p.on)?;
    Some(played_row(rows, &p))
}

/// The send of `row`, as a set names it, or a Take.
pub(super) fn send_entry(devices: &[Device], rows: &[RowAt], row: &RowAt) -> SetSendEntry {
    let mut e = SetSendEntry {
        device_name: row.device_name.clone(),
        name: row.name.clone(),
        ..SetSendEntry::default()
    };
    if let Some((d, s)) = send_of(devices, row) {
        e.device_id = aid_of(d);
        let its = d.send_states.iter().find(|x| x.endpoint == s.id);
        e.uid = its.map_or(String::new(), |x| x.uid.clone());
    }
    let its = |s: &&StreamSeenEntry| {
        s.name == row.name && s.destination == row.destination && s.session_id != 0
    };
    // Two may send by one name to one address: which session is its own the sender knows. Of the
    // others' word only what leaves no doubt counts.
    let sender = send_of(devices, row).map(|(d, _)| d);
    let own = sender.and_then(|d| d.streams_seen.iter().filter(its).find(|s| s.own));
    let one = || {
        let mut all = devices.iter().flat_map(|d| &d.streams_seen).filter(its);
        let first = all.next()?;
        let same =
            |s: &StreamSeenEntry| (&s.origin, s.session_id) == (&first.origin, first.session_id);
        all.all(same).then_some(first)
    };
    if let Some(s) = own.or_else(one) {
        e.origin.clone_from(&s.origin);
        e.session_id = s.session_id;
    }
    let of_it = |r: &&RowAt| {
        r.device == row.device && r.name == row.name && r.destination == row.destination
    };
    for r in rows.iter().filter(of_it) {
        let label = input_step(devices, r).map_or(String::new(), |s| s.label);
        e.channels.push(label);
    }
    e
}

/// A set being made.
struct Making<'a> {
    devices: &'a [Device],
    rows: &'a [RowAt],
    set: SetEntry,
}

impl Making<'_> {
    /// The place of `row`'s send among the set's, and its channel.
    fn send(&mut self, row: &RowAt) -> (u16, u16) {
        let e = send_entry(self.devices, self.rows, row);
        self.place(e, row.channel)
    }

    fn place(&mut self, e: SetSendEntry, channel: u16) -> (u16, u16) {
        let sends = &mut self.set.sends;
        let at = sends.iter().position(|x| *x == e).unwrap_or_else(|| {
            sends.push(e);
            sends.len() - 1
        });
        (at as u16, channel)
    }

    /// `d` among the set's devices, its names as they are now.
    fn device(&mut self, d: &Device) -> usize {
        let id = aid_of(d);
        let same = |x: &SetDeviceEntry| match id == [0; 16] {
            true => x.device_id == id && x.name == d.name,
            false => x.device_id == id,
        };
        let at = self.set.devices.iter().position(same);
        let at = at.unwrap_or_else(|| {
            self.set.devices.push(SetDeviceEntry::default());
            self.set.devices.len() - 1
        });
        let e = &mut self.set.devices[at];
        e.device_id = id;
        e.name.clone_from(&d.name);
        e.location = Location::of(d).text();
        at
    }

    /// `output` of `d` is to play `to`.
    fn add(&mut self, d: &Device, output: u16, to: Option<&RowAt>) {
        let source = to.map(|r| self.send(r));
        let at = self.device(d);
        let e = &mut self.set.devices[at];
        e.lines.push(SetLine::Route { output, source }.entry());
        let name = port(d, output).map_or(String::new(), |p| p.name);
        match e.outputs.iter_mut().find(|o| o.number == output) {
            Some(o) => o.name = name,
            None => e.outputs.push(SetOutputEntry {
                number: output,
                name,
            }),
        }
    }
}

/// A new set of what plays now, and what was left out of it: devices that cannot be read. An
/// output that plays nothing is in it, as nothing. `planned`: what waits in the lock
/// ([`super::take::Take::planned`]), for [`Scope::Planned`] alone.
pub fn save(
    m: &Matrix,
    devices: &[Device],
    scope: &Scope,
    planned: &[Change],
    how: &Saving,
) -> (SetEntry, Vec<String>) {
    let rows = rows_of(m);
    let k = Known::new(devices);
    let mut making = Making {
        devices,
        rows: &rows,
        set: SetEntry {
            format: FORMAT,
            id: how.id,
            edit: how.edit,
            name: how.name.trim().to_string(),
            saved_at: how.at.clone(),
            saved_by: how.by.clone(),
            ..SetEntry::default()
        },
    };
    let mut left_out = Vec::new();
    if *scope == Scope::Planned {
        for c in planned {
            if let Some(d) = devices.iter().find(|d| d.id == c.device) {
                making.add(d, c.output, c.to.as_ref());
            }
        }
        return (making.set, left_out);
    }
    for (d, outputs) in receivers(m, devices) {
        let within = match scope {
            Scope::Location(l) => Location::of(d).0.starts_with(&l.0),
            Scope::Device(id) => d.id == *id,
            _ => true,
        };
        if !within {
            continue;
        }
        if !is_read(d) {
            left_out.push([&d.name, " is not reachable"].concat());
            continue;
        }
        for output in outputs {
            making.add(d, output, heard(&k, &rows, d, output).as_ref());
        }
    }
    (making.set, left_out)
}

/// Where a line of a set leads now.
struct Here {
    change: Change,
    by_name: bool,
}

/// `set` with the devices and sends that are here.
struct Finder<'a> {
    set: &'a SetEntry,
    devices: &'a [Device],
    rows: Vec<RowAt>,
    k: Known,
}

impl<'a> Finder<'a> {
    fn new(set: &'a SetEntry, m: &Matrix, devices: &'a [Device]) -> Finder<'a> {
        Finder {
            set,
            devices,
            rows: rows_of(m),
            k: Known::new(devices),
        }
    }

    /// The device that `e` names, or why it cannot be used.
    fn device(&self, e: &SetDeviceEntry) -> Result<&'a Device, String> {
        let name = &e.name;
        let found = if e.device_id == [0; 16] {
            only(self.devices.iter().filter(|d| d.name == *name))
        } else {
            // Of two entries with one ID (an engine at two addresses), the one that can be read.
            let its = || self.devices.iter().filter(|d| aid_of(d) == e.device_id);
            its().find(|d| is_read(d)).or(its().next())
        };
        match found {
            Some(d) if is_read(d) => Ok(d),
            Some(d) => Err([&d.name, " is not reachable"].concat()),
            None => Err([name, " not found"].concat()),
        }
    }

    /// The row of channel `channel` of `e`, and whether only its name says so.
    fn row(&self, e: &SetSendEntry, channel: u16) -> Result<(RowAt, bool), String> {
        let name = display_name(&e.name);
        // The stream: any of its rows.
        let own = |r: &&RowAt| {
            let of = send_of(self.devices, r).filter(|(d, _)| {
                e.device_id != [0; 16] && aid_of(d) == e.device_id && !e.uid.is_empty()
            });
            of.is_some_and(|(d, s)| {
                let mut all = d.send_states.iter();
                all.any(|x| x.endpoint == s.id && x.uid == e.uid)
            })
        };
        let session = |r: &&RowAt| {
            let mut seen = self.devices.iter().flat_map(|d| &d.streams_seen);
            e.session_id != 0
                && seen.any(|s| {
                    let same = s.session_id == e.session_id && s.origin == e.origin;
                    same && s.name == r.name && s.destination == r.destination
                })
        };
        let live = || self.rows.iter().filter(|r| !r.missing);
        let mut by_name = false;
        let found = live().find(own).or_else(|| live().find(session));
        let found = found.or_else(|| {
            by_name = true;
            let mut named: Vec<&RowAt> = live().filter(|r| r.name == e.name).collect();
            named.dedup_by(|a, b| a.device == b.device && a.destination == b.destination);
            only(named.into_iter())
        });
        let Some(its) = found else {
            return Err([&name, " not found"].concat());
        };
        let of_it = |r: &&RowAt| {
            r.device == its.device && r.name == its.name && r.destination == its.destination
        };
        match live().filter(of_it).find(|r| r.channel == channel) {
            Some(r) => Ok((r.clone(), by_name)),
            None => Err(format!(
                "{} has no channel {channel}",
                display_name(&its.name)
            )),
        }
    }

    /// Where `line` of `e`, which is `d` now, leads.
    fn line(&self, e: &SetDeviceEntry, d: &Device, line: &SetLineEntry) -> Result<Here, String> {
        let Some(SetLine::Route { output, source }) = line.read() else {
            return Err([&d.name, ": a line of a newer version"].concat());
        };
        let was = e.outputs.iter().find(|o| o.number == output);
        let was = was.map_or("", |o| o.name.as_str());
        let called = match was {
            "" => format!("{} Out {output}", d.name),
            _ => format!("{} {was}", d.name),
        };
        let Some(p) = port(d, output) else {
            return Err([&called, " not found"].concat());
        };
        // A Dante output's number may be another's later; a card's output is its number.
        if is_block(output) && p.name != was {
            return Err([&called, " not found"].concat());
        }
        let mut by_name = false;
        let mut to = None;
        if let Some((at, channel)) = source {
            let Some(send) = self.set.sends.get(usize::from(at)) else {
                return Err([&called, ": its source is not in the set"].concat());
            };
            let (row, named) = self
                .row(send, channel)
                .map_err(|why| [&called, ": ", &why].concat())?;
            by_name = named;
            to = Some(row);
        }
        Ok(Here {
            change: Change {
                device: d.id.clone(),
                output,
                to,
            },
            by_name,
        })
    }
}

/// What `set` would change now; of `scope` only, where that is a location or a device.
pub fn compare(set: &SetEntry, m: &Matrix, devices: &[Device], scope: &Scope) -> Compared {
    let f = Finder::new(set, m, devices);
    let mut out = Compared::default();
    for e in &set.devices {
        let within = match scope {
            Scope::Location(l) => Location::parse(&e.location).0.starts_with(&l.0),
            Scope::Device(id) => {
                let its = devices.iter().find(|d| d.id == *id);
                its.is_some_and(|d| f.device(e).is_ok_and(|x| x.id == d.id))
            }
            _ => true,
        };
        if !within || e.lines.is_empty() {
            continue;
        }
        let d = match f.device(e) {
            Ok(d) => d,
            Err(why) => {
                out.left_out.push(why);
                continue;
            }
        };
        for line in &e.lines {
            let here = f.line(e, d, line);
            let here = here.and_then(|h| Ok((stands(&f.k, &f.rows, devices, &h.change)?, h)));
            match here {
                Ok((Stands { is: true, .. }, _)) => out.right += 1,
                Ok((s, h)) => {
                    out.differs.push(Differs {
                        device: s.device,
                        output: s.output,
                        to: s.to,
                        now: s.now,
                        by_name: h.by_name,
                    });
                    out.changes.push(h.change);
                }
                Err(why) => out.left_out.push(why),
            }
        }
    }
    out
}

/// `set` saved over: each of its outputs as it is planned, else as it plays now, and the planned
/// ones that it did not have. A line that cannot be told now keeps what it said.
pub fn edited(
    set: &SetEntry,
    m: &Matrix,
    devices: &[Device],
    planned: &[Change],
    how: &Saving,
) -> SetEntry {
    let f = Finder::new(set, m, devices);
    let mut making = Making {
        devices,
        rows: &f.rows,
        set: SetEntry {
            format: FORMAT,
            id: set.id,
            edit: how.edit,
            earlier: after(set),
            name: how.name.trim().to_string(),
            saved_at: how.at.clone(),
            saved_by: how.by.clone(),
            flags: set.flags & set_flags::PROTECTED,
            ..SetEntry::default()
        },
    };
    let mut done: Vec<(String, u16)> = Vec::new();
    for e in &set.devices {
        let d = f.device(e);
        for line in &e.lines {
            let route = match line.read() {
                Some(SetLine::Route { output, source }) => Some((output, source)),
                _ => None,
            };
            if let (Ok(d), Some((output, _))) = (&d, route) {
                let was = e.outputs.iter().find(|o| o.number == output);
                let its = port(d, output)
                    .filter(|p| !is_block(output) || was.is_some_and(|o| o.name == p.name));
                if its.is_some() {
                    let plan = planned
                        .iter()
                        .find(|c| c.device == d.id && c.output == output);
                    let to = match plan {
                        Some(c) => c.to.clone(),
                        None => heard(&f.k, &f.rows, d, output),
                    };
                    making.add(d, output, to.as_ref());
                    done.push((d.id.clone(), output));
                    continue;
                }
            }
            making.keep(set, e, line, route);
        }
    }
    for c in planned {
        let its = |x: &(String, u16)| x.0 == c.device && x.1 == c.output;
        if let Some(d) = devices.iter().find(|d| d.id == c.device) {
            if !done.iter().any(its) {
                making.add(d, c.output, c.to.as_ref());
            }
        }
    }
    making.set
}

/// Whether a line has its output play something.
pub fn is_on(line: &SetLineEntry) -> bool {
    matches!(
        line.read(),
        Some(SetLine::Route {
            source: Some(_),
            ..
        })
    )
}

/// The devices that receive, in the matrix's order.
pub fn receiving<'a>(m: &Matrix, devices: &'a [Device]) -> Vec<&'a Device> {
    receivers(m, devices).into_iter().map(|x| x.0).collect()
}

/// `set`, new, in the place of `old`, which had its name.
pub fn instead(old: &SetEntry, set: SetEntry) -> SetEntry {
    SetEntry {
        id: old.id,
        earlier: after(old),
        flags: old.flags & set_flags::PROTECTED,
        ..set
    }
}

/// What an edit made from `set` names as the edits before it.
fn after(set: &SetEntry) -> Vec<[u8; 16]> {
    let all = std::iter::once(&set.edit).chain(&set.earlier);
    all.take(EARLIER).copied().collect()
}

impl Making<'_> {
    /// A line of an older set, as it was.
    fn keep(
        &mut self,
        set: &SetEntry,
        e: &SetDeviceEntry,
        line: &SetLineEntry,
        route: Option<(u16, Option<(u16, u16)>)>,
    ) {
        let mut line = line.clone();
        if let Some((output, Some((at, channel)))) = route {
            // Its send has another place in this one.
            if let Some(send) = set.sends.get(usize::from(at)) {
                let source = Some(self.place(send.clone(), channel));
                line = SetLine::Route { output, source }.entry();
            }
        }
        let its = |x: &SetDeviceEntry| x.device_id == e.device_id && x.name == e.name;
        let by_id = |x: &SetDeviceEntry| e.device_id != [0; 16] && x.device_id == e.device_id;
        let all = &mut self.set.devices;
        let at = all.iter().position(|x| its(x) || by_id(x));
        let at = at.unwrap_or_else(|| {
            all.push(SetDeviceEntry {
                lines: Vec::new(),
                outputs: Vec::new(),
                ..e.clone()
            });
            all.len() - 1
        });
        if let Some((output, _)) = route {
            let named = e.outputs.iter().find(|o| o.number == output);
            let has = all[at].outputs.iter().any(|o| o.number == output);
            all[at].outputs.extend(named.filter(|_| !has).cloned());
        }
        all[at].lines.push(line);
    }
}

/// `set` renamed, protected or not.
pub fn renamed(set: &SetEntry, protected: bool, how: &Saving) -> SetEntry {
    SetEntry {
        edit: how.edit,
        earlier: after(set),
        name: how.name.trim().to_string(),
        saved_at: how.at.clone(),
        saved_by: how.by.clone(),
        flags: u16::from(protected) * set_flags::PROTECTED,
        ..set.clone()
    }
}

/// The mark that `set` was deleted: an engine that was off does not bring it back.
pub fn deleted(set: &SetEntry, how: &Saving) -> SetEntry {
    SetEntry {
        flags: set_flags::DELETED,
        sends: Vec::new(),
        devices: Vec::new(),
        ..renamed(
            set,
            false,
            &Saving {
                name: set.name.clone(),
                ..how.clone()
            },
        )
    }
}

/// `was` put back after `now`, a save over it or its deletion: Undo.
pub fn restored(was: &SetEntry, now: &SetEntry, how: &Saving) -> SetEntry {
    SetEntry {
        edit: how.edit,
        earlier: after(now),
        ..was.clone()
    }
}

/// What the engines' copies of one set need so that all are alike.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Alike {
    /// The edit that is newest, and the engines that are to be given it.
    Give { edit: [u8; 16], to: Vec<String> },
    /// Changed on two screens at once: neither was made from the other. Each edit, once.
    Clash(Vec<[u8; 16]>),
}

/// One engine's copy of a set: its key, the edit, and the edits that it was made from.
pub type Copy = (String, [u8; 16], Vec<[u8; 16]>);

/// How the copies of one set are made alike; `without`: engines that keep sets and lack it.
/// Nothing when they are.
pub fn alike(copies: &[Copy], without: &[String]) -> Option<Alike> {
    let mut edits: BTreeMap<[u8; 16], &[[u8; 16]]> = BTreeMap::new();
    for (_, edit, earlier) in copies {
        edits.insert(*edit, earlier);
    }
    // Those that no other was made from.
    let newest: Vec<[u8; 16]> = edits
        .keys()
        .filter(|e| !edits.iter().any(|(x, from)| x != *e && from.contains(e)))
        .copied()
        .collect();
    let [edit] = newest[..] else {
        return (!newest.is_empty()).then_some(Alike::Clash(newest));
    };
    let old = copies.iter().filter(|c| c.1 != edit).map(|c| &c.0);
    let to: Vec<String> = old.chain(without).cloned().collect();
    (!to.is_empty()).then_some(Alike::Give { edit, to })
}

#[cfg(test)]
mod tests;
