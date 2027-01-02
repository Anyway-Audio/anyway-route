// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Take: several outputs' sources in one call, all of them or none, saved once; and Undo.
//!
//! - **Which stream.** A line names its stream by the device and its send, by the origin and the
//!   session, and by the name. It is looked for in that order among the streams announced now,
//!   then among those subscribed to. One that is known to be another device's is never taken, and
//!   a line that names a device is never found by the name alone.
//! - **What is made** is what the same lines would make one after another
//!   (`Patch::routed`, the rules of one click).
//! - **Asked twice** (the answer was lost): the same answer, and nothing is done.
//! - **Undo** is a set that the engine makes of each Take, in memory. Taken, it puts back the
//!   subscriptions as they were, but only on outputs that still play what the Take made: what
//!   somebody changed since stays, and is named.
//!
//! The answers and the Undos are not in a file: a Take is one save, and an engine started again
//! has nobody waiting for an answer.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use anyway_control_face::numbers::{limits, set_flags, source_match, take_result};
use anyway_control_face::wire::{
    SetDeviceEntry, SetEntry, SetHeadEntry, SetLine, SetLineEntry, SetOutputEntry, SetSendEntry,
    SourceKey, TakeAnswerEntry, TakeEntry, TakeLineEntry, TakeResultEntry, FORMAT,
};
use anyway_stream_proto::sdp::StreamInfo;

use super::*;
use crate::patch::{RoutesEdit, TakeSource};
use crate::unit::Unit;

/// The Takes answered lately, the newest last.
#[derive(Debug, Default)]
pub struct Takes {
    pub(super) sets: crate::sets::Kept,
    /// Goes up whenever the list of sets changes, the Undos' among them.
    number: u32,
    answers: VecDeque<([u8; 8], TakeAnswerEntry)>,
    undos: VecDeque<Undo>,
}

/// Why a Take has no answer.
#[derive(Debug, PartialEq)]
pub enum TakeRefused {
    /// It has no lines, and names a set that is not kept here.
    NoSuchSet,
    /// The engine takes no change now, or could not save it.
    Refused(Refused),
}

impl From<Refused> for TakeRefused {
    fn from(e: Refused) -> TakeRefused {
        TakeRefused::Refused(e)
    }
}

/// What an output is on: a subscription, its channel, and whether that is on.
type On = Option<(u32, u16, bool)>;

/// What puts back what one Take changed.
#[derive(Debug)]
struct Undo {
    id: [u8; 16],
    take: [u8; 8],
    /// The set the Take was of.
    name: String,
    unix_ms: u64,
    by: String,
    /// Each output it changed: what it was on, and what the Take put it on.
    lines: Vec<(u16, On, On)>,
    /// The subscriptions it changed or removed, as they were.
    before: Vec<Subscription>,
    /// Those it changed or added, as it left them.
    made: Vec<Subscription>,
}

/// A stream announced now.
struct Heard<'a> {
    stream: &'a StreamInfo,
    /// The devices found where it is sent from.
    at: Option<&'a BTreeSet<String>>,
    /// Its uid, when it is one of this engine's own sends.
    own: Option<&'a str>,
}

/// The stream a line is to play.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Found {
    /// This one of those announced.
    Heard(usize),
    /// Not announced: what this subscription is to.
    Kept(u32),
}

/// What a line asks, before anything is made.
struct Asked {
    output: u16,
    to: Option<(Found, u16)>,
    result: u8,
    matched: u8,
}

fn unit_of(s: &Subscription) -> Unit {
    let known = s.identity.as_deref().and_then(Unit::parse);
    known.unwrap_or_default()
}

/// A device ID as text; None: not known.
fn id_text(aid: &[u8; 16]) -> Option<String> {
    (*aid != [0; 16]).then(|| crate::network::device_id(aid))
}

fn id_bytes(text: Option<&str>) -> [u8; 16] {
    let n = text.and_then(|t| u128::from_str_radix(t, 16).ok());
    n.unwrap_or(0).to_be_bytes()
}

/// The origin and session a line names, when it does.
fn session_in(key: &SourceKey) -> Option<(Ipv4Addr, u64)> {
    let origin = key.origin.parse().ok()?;
    (key.session_id != 0).then_some((origin, key.session_id))
}

/// The one there is, if there is one and no more.
fn only<T>(mut all: impl Iterator<Item = T>) -> Option<T> {
    let first = all.next()?;
    all.next().is_none().then_some(first)
}

/// What each output with a subscription is on.
fn on_of(p: &Patch) -> BTreeMap<u16, (u32, u16, bool)> {
    let mut out = BTreeMap::new();
    for s in &p.subscriptions {
        for m in &s.map {
            out.entry(m.output).or_insert((s.id, m.channel, s.enabled));
        }
    }
    out
}

/// The outputs that are on something else in `b` than in `a`.
fn moved(a: &Patch, b: &Patch) -> Vec<(u16, On, On)> {
    let (a, b) = (on_of(a), on_of(b));
    let all: BTreeSet<u16> = a.keys().chain(b.keys()).copied().collect();
    all.into_iter()
        .map(|o| (o, a.get(&o).copied(), b.get(&o).copied()))
        .filter(|(_, was, now)| was != now)
        .collect()
}

/// What of it can be heard: a subscription that is off plays nothing.
fn heard_of(on: On) -> Option<(u32, u16)> {
    on.filter(|on| on.2).map(|on| (on.0, on.1))
}

/// Whether a subscription, as it was and as it is, is to one stream still: its device decides
/// where both are known, else its session, else its name. One followed to another session with no
/// device known reads as another: nobody can tell it from one chosen since.
fn is_still(was: &Subscription, now: &Subscription) -> bool {
    if let (Some(a), Some(b)) = (unit_of(was).device, unit_of(now).device) {
        return a == b && was.name == now.name;
    }
    match (session_of(was), session_of(now)) {
        (Some(a), Some(b)) if a.1 != 0 && b.1 != 0 => a == b,
        _ => was.name == now.name,
    }
}

/// Whether `s`, known to be device `of`'s, is to the stream that `key` names, as far as is known
/// of both.
fn is_to(s: &Subscription, of: Option<String>, key: &SourceKey) -> bool {
    let session = session_of(s).filter(|x| x.1 != 0);
    let same_session = session.zip(session_in(key)).map(|(a, b)| a == b);
    let named = !key.name.is_empty() && s.name == key.name;
    // One origin, session and name are one stream. Which device sends it is told by its address,
    // and that can be the wrong one of two on one computer.
    if named && same_session == Some(true) {
        return true;
    }
    if let (Some(a), Some(b)) = (of, id_text(&key.device_id)) {
        return a == b && (named || same_session == Some(true));
    }
    same_session.unwrap_or(named)
}

impl Heard<'_> {
    /// Whether device `id` sends it; None: that is not known.
    fn is_of(&self, id: &str, own: Option<&str>) -> Option<bool> {
        match (self.own, own) {
            (Some(_), Some(own)) => Some(own == id),
            // Not by this engine, though its address may be this one's.
            (None, Some(own)) if own == id => Some(false),
            // From this computer: it runs other engines, and those not found yet are there too.
            (None, Some(own)) if self.at.is_some_and(|at| at.contains(own)) => {
                self.at.is_some_and(|at| at.contains(id)).then_some(true)
            }
            _ => self.at.map(|at| at.contains(id)),
        }
    }

    /// Whether nobody else is found where it is sent from.
    fn is_alone(&self) -> bool {
        self.own.is_some() || self.at.is_some_and(|at| at.len() == 1)
    }

    fn session(&self) -> (Ipv4Addr, u64) {
        (self.stream.origin, self.stream.session_id)
    }
}

/// The streams announced, and what the patch says of its own.
struct Streams<'a> {
    heard: Vec<Heard<'a>>,
    own: Option<String>,
    core: &'a Core,
}

impl<'a> Streams<'a> {
    fn of(core: &'a Core) -> Streams<'a> {
        let mut once = BTreeSet::new();
        let heard = core
            .resolver
            .heard_now()
            .filter(|(s, _)| once.insert((s.origin, s.session_id, s.name.as_str())))
            .map(|(stream, at)| {
                let its = |s: &&SendStream| {
                    (s.session_id, s.group, s.port)
                        == (stream.session_id, stream.destination, stream.port)
                };
                let own = core.patch.sends.iter().find(its);
                Heard {
                    stream,
                    at,
                    own: own.map(|s| s.uid.as_str()),
                }
            })
            .collect();
        Streams {
            heard,
            own: id_text(&core.identity.aid),
            core,
        }
    }

    /// Those with this name.
    fn named<'b>(&'b self, name: &'b str) -> impl Iterator<Item = usize> + Clone + 'b {
        let all = self.heard.iter().enumerate();
        all.filter(move |(_, h)| h.stream.name == name)
            .map(|(i, _)| i)
    }

    /// The stream that `key` names, and by what it was found.
    fn find(&self, key: &SourceKey) -> Option<(Found, u8)> {
        let device = id_text(&key.device_id);
        let of = |h: &Heard| {
            let d = device.as_deref()?;
            h.is_of(d, self.own.as_deref())
        };
        let at =
            |f: &dyn Fn(&Heard) -> bool| only((0..self.heard.len()).filter(|i| f(&self.heard[*i])));
        let session = |h: &Heard| key.session_id != 0 && h.stream.session_id == key.session_id;
        let named = |h: &Heard| !key.name.is_empty() && h.stream.name == key.name;
        let its = |h: &Heard| of(h) == Some(true);
        let by_device = at(&|h| its(h) && !key.uid.is_empty() && h.own == Some(key.uid.as_str()))
            .or_else(|| at(&|h| its(h) && session(h)))
            .or_else(|| at(&|h| its(h) && h.is_alone() && named(h)));
        if let Some(i) = by_device {
            return Some((Found::Heard(i), source_match::DEVICE));
        }
        let asked = session_in(key);
        let may = |h: &Heard| of(h) != Some(false);
        if let Some(i) = at(&|h| asked == Some(h.session()) && may(h)) {
            return Some((Found::Heard(i), source_match::SESSION));
        }
        // Not announced now, but subscribed to.
        let subs = &self.core.patch.subscriptions;
        for s in subs {
            let of = self.core.device_of(s);
            let same = session_of(s).is_some() && session_of(s) == asked;
            match (&of, &device) {
                (Some(a), Some(b)) if a != b => {}
                (Some(_), Some(_)) if same || s.name == key.name => {
                    return Some((Found::Kept(s.id), source_match::DEVICE))
                }
                _ if same => return Some((Found::Kept(s.id), source_match::SESSION)),
                _ => {}
            }
        }
        if device.is_some() || key.name.is_empty() {
            return None;
        }
        // By the name, if only one has it: of those announced, and those subscribed to.
        let mut kept = subs.iter().filter(|s| {
            let heard = || self.named(&s.name).any(|i| self.is_on(s, i));
            s.name == key.name && !heard()
        });
        let found = match (kept.next(), only(self.named(&key.name))) {
            (None, Some(i)) => Found::Heard(i),
            (Some(k), None) if self.named(&key.name).next().is_none() => {
                if kept.any(|s| !is_still(k, s)) {
                    return None;
                }
                Found::Kept(k.id)
            }
            _ => return None,
        };
        Some((found, source_match::NAME))
    }

    /// Whether a subscription is to the stream announced as `i`.
    fn is_on(&self, s: &Subscription, i: usize) -> bool {
        let h = &self.heard[i];
        if s.name != h.stream.name {
            return false;
        }
        let known = self.core.device_of(s);
        let its = known.and_then(|d| h.is_of(&d, self.own.as_deref()));
        match its {
            Some(false) => return false,
            Some(true) if h.is_alone() => return true,
            _ => {}
        }
        // As a click has it: the one there is of the name. Of two that one address sends the list
        // has only the later, as after a restart: one joined to the other, still announced, is not
        // on this.
        let resolver = &self.core.resolver;
        let elsewhere = resolver.joined(s.id).is_some_and(|(j, _)| {
            (j.destination, j.port) != (h.stream.destination, h.stream.port)
                && !resolver.described_by(s.id).is_empty()
        });
        let stored = || {
            let sdp = s.paths.first()?.sdp.as_deref()?;
            let sdp = anyway_stream_proto::sdp::Sdp::parse(sdp).ok()?;
            sdp.streams().into_iter().next()
        };
        // One that is off, or has no outputs, is joined to none: its description tells.
        let elsewhere = elsewhere
            || resolver.joined(s.id).is_none()
                && stored().is_some_and(|d| {
                    let mut all = resolver.announced_as(&s.name);
                    (d.destination, d.port) != (h.stream.destination, h.stream.port)
                        && all.any(|a| (a.destination, a.port) == (d.destination, d.port))
                });
        if self.named(&s.name).count() == 1 && !elsewhere {
            return true;
        }
        let joined = self.core.resolver.joined(s.id).map(|(j, _)| j.clone());
        joined.or_else(stored).is_some_and(|j| match j.session_id {
            0 => (j.destination, j.port) == (h.stream.destination, h.stream.port),
            id => (j.origin, id) == h.session(),
        })
    }

    fn is(&self, s: &Subscription, of: Found) -> bool {
        match of {
            Found::Heard(i) => self.is_on(s, i),
            Found::Kept(id) => {
                s.id == id
                    || (self.core.patch.get(id)).is_some_and(|k| k.name == s.name && is_still(k, s))
            }
        }
    }

    /// What a new subscription to it starts from: its name, as a click has it; its description
    /// too where another has that name.
    fn source(&self, of: Found) -> TakeSource {
        match of {
            Found::Heard(i) => {
                let name = &self.heard[i].stream.name;
                let mut subs = self.core.patch.subscriptions.iter();
                let shared = self.named(name).count() > 1
                    || subs.any(|s| s.name == *name && !self.is_on(s, i));
                let sdp = shared.then(|| self.heard[i].stream.to_sdp());
                TakeSource {
                    name: name.clone(),
                    follow: self.core.follow_of(name, sdp.as_deref()),
                    identity: None,
                    sdp,
                }
            }
            Found::Kept(id) => {
                let s = self.core.patch.get(id).expect("found among them");
                TakeSource {
                    name: s.name.clone(),
                    follow: s.follow.unwrap_or(Follow::Name),
                    identity: s.identity.clone(),
                    sdp: s.paths.first().and_then(|p| p.sdp.clone()),
                }
            }
        }
    }
}

impl Core {
    /// The device a subscription's stream is known to be of. This engine's own ID, which is told by
    /// the address, says so only of what this engine sends: a second engine of the computer has
    /// that address too.
    fn device_of(&self, s: &Subscription) -> Option<String> {
        let unit = unit_of(s);
        let device = unit.device?;
        let own = id_text(&self.identity.aid).is_some_and(|own| own == device);
        let sent = || {
            let session = session_of(s).or(unit.session).map(|x| x.1);
            let mut sends = self.patch.sends.iter();
            sends.any(|x| Some(x.session_id) == session)
        };
        (!own || sent()).then_some(device)
    }

    /// Does a Take, or gives the answer it gave it before. All of its lines are made, or none;
    /// those of a set it keeps (a Take with no lines), and of an Undo, as far as they can be:
    /// the others are left as they are, and named.
    pub fn take_routes(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        take: &TakeEntry,
    ) -> Result<TakeAnswerEntry, TakeRefused> {
        let answered = self.takes.answers.iter().find(|(n, _)| *n == take.number);
        if let Some((_, answer)) = answered {
            return Ok(answer.clone());
        }
        let undo = |u: &Undo| u.id == take.set;
        let answer = if !take.lines.is_empty() {
            self.take_of(now_ms, unix_ms, take, &take.name, &take.lines, true)?
        } else if let Some(i) = self.takes.undos.iter().position(undo) {
            self.take_back(now_ms, unix_ms, take, i)?
        } else {
            let (name, lines) = self.own_lines(&take.set).ok_or(TakeRefused::NoSuchSet)?;
            self.take_of(now_ms, unix_ms, take, &name, &lines, false)?
        };
        self.takes.answers.push_back((take.number, answer.clone()));
        if self.takes.answers.len() > limits::TAKES_KEPT {
            self.takes.answers.pop_front();
        }
        Ok(answer)
    }

    /// `whole`: one line that cannot be done stops all of them.
    fn take_of(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        take: &TakeEntry,
        name: &str,
        lines: &[TakeLineEntry],
        whole: bool,
    ) -> Result<TakeAnswerEntry, TakeRefused> {
        let streams = Streams::of(self);
        let mut asked: Vec<Asked> = lines.iter().map(|l| self.asked(&streams, l)).collect();
        if whole && asked.iter().any(|a| a.result != take_result::DONE) {
            return Ok(refused(asked));
        }
        let mut found: Vec<Found> = Vec::new();
        let mut made = Vec::new();
        for a in asked.iter().filter(|a| a.result == take_result::DONE) {
            let to = a.to.map(|(of, channel)| {
                let at = found.iter().position(|f| *f == of).unwrap_or_else(|| {
                    found.push(of);
                    found.len() - 1
                });
                (at, channel)
            });
            made.push((a.output, to));
        }
        let sources: Vec<TakeSource> = found.iter().map(|f| streams.source(*f)).collect();
        let edit = self
            .patch
            .routed(&made, &sources, &|s, at| streams.is(s, found[at]))
            .and_then(|mut copy| {
                self.drop_emptied(&mut copy);
                let outputs = moved(&self.patch, &copy).into_iter().map(|(o, ..)| o);
                let played = self.patch.played_in(&copy, outputs);
                self.patch.edited(copy, played)
            })
            .map_err(Refused::from);
        // What is on already asks for no room.
        let already: BTreeSet<u16> = asked
            .iter()
            .filter(|a| match (a.to, self.patch.playing(a.output)) {
                (Some((of, channel)), Some((s, on))) => channel == on && streams.is(s, of),
                (to, _) => to.is_none(),
            })
            .map(|a| a.output)
            .collect();
        let of = match name {
            "" => "".into(),
            n => entry!(Info, Control, " ({})", line::name(n)),
        };
        let undo = match self.take_and_keep(now_ms, unix_ms, take, name, edit, of) {
            Ok(id) => id,
            Err(e) if is_no_room(&e) => {
                let stopped = asked.iter_mut().filter(|a| a.result == take_result::DONE);
                for a in stopped.filter(|a| !already.contains(&a.output)) {
                    a.result = take_result::NO_ROOM;
                }
                return Ok(refused(asked));
            }
            Err(e) => return Err(e.into()),
        };
        Ok(TakeAnswerEntry {
            format: FORMAT,
            applied: asked.iter().any(|a| a.result == take_result::DONE),
            undo,
            results: asked.iter().map(Asked::answer).collect(),
        })
    }

    /// Makes the edit, and keeps what undoes it. Returns the Undo's ID; zeros when nothing was
    /// changed.
    fn take_and_keep(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        take: &TakeEntry,
        name: &str,
        edit: Result<RoutesEdit, Refused>,
        of: Line,
    ) -> Result<[u8; 16], Refused> {
        let edit = edit?;
        let was = |id: &u32| self.patch.get(*id).cloned();
        let mut before: Vec<Subscription> = edit.changed.iter().filter_map(was).collect();
        before.extend(edit.removed.iter().cloned());
        let is = |id: &u32| edit.patch.get(*id).cloned();
        let undo = Undo {
            id: new_id(),
            take: take.number,
            name: name.to_string(),
            unix_ms,
            by: self.who.name.clone(),
            lines: moved(&self.patch, &edit.patch),
            before,
            made: edit
                .changed
                .iter()
                .chain(&edit.added)
                .filter_map(is)
                .collect(),
        };
        let edit = self.take_edit(now_ms, unix_ms, edit, &[], of, Core::upsert, true)?;
        if edit.is_empty() {
            return Ok([0; 16]);
        }
        let id = undo.id;
        self.takes.undos.push_back(undo);
        if self.takes.undos.len() > limits::UNDOS_KEPT {
            self.takes.undos.pop_front();
        }
        self.sets_changed();
        Ok(id)
    }

    /// What a line asks, and whether it can be done as things are.
    fn asked(&self, streams: &Streams, l: &TakeLineEntry) -> Asked {
        let to = (!l.to.is_nothing()).then(|| (streams.find(&l.to), l.to.channel));
        let playing = self.patch.playing(l.output);
        let expected = match playing {
            None => l.expects.is_nothing(),
            Some((s, channel)) => {
                channel == l.expects.channel && is_to(s, self.device_of(s), &l.expects)
            }
        };
        let too_high = l.to.channel > crate::patch::MAX_ROUTE_CHANNEL;
        let result = if !self.patch.has_output(l.output) {
            take_result::NO_SUCH_OUTPUT
        } else if l.asked && !expected {
            take_result::CHANGED_SINCE
        } else if too_high || matches!(to, Some((None, _))) {
            take_result::SOURCE_NOT_HEARD
        } else {
            take_result::DONE
        };
        let found = to.and_then(|(found, channel)| Some((found?, channel)));
        Asked {
            output: l.output,
            to: found.map(|((of, _), channel)| (of, channel)),
            result,
            matched: found.map_or(source_match::NONE, |((_, by), _)| by),
        }
    }

    /// Takes Undo `i`.
    fn take_back(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        take: &TakeEntry,
        i: usize,
    ) -> Result<TakeAnswerEntry, TakeRefused> {
        let undo = &self.takes.undos[i];
        let now = on_of(&self.patch);
        let as_it_was = |output: &u16, was: On| {
            let now = now.get(output).copied();
            let same = |(id, _, _)| {
                let was = undo.before.iter().find(|s| s.id == id);
                was.is_none_or(|w| self.patch.get(id).is_some_and(|s| is_still(w, s)))
            };
            now == was && now.is_none_or(same)
        };
        let as_made = |output: &u16, made: On| {
            let now = heard_of(now.get(output).copied());
            let same = |(id, _)| {
                let made = undo.made.iter().find(|s| s.id == id);
                made.is_none_or(|m| self.patch.get(id).is_some_and(|s| is_still(m, s)))
            };
            now == heard_of(made) && now.is_none_or(same)
        };
        let mut asked = Vec::new();
        let mut back = Vec::new();
        for (output, was, made) in &undo.lines {
            let result = if !self.patch.has_output(*output) {
                take_result::NO_SUCH_OUTPUT
            } else if as_it_was(output, *was) {
                take_result::DONE
            } else if as_made(output, *made) {
                back.push((*output, *was));
                take_result::DONE
            } else {
                take_result::CHANGED_SINCE
            };
            // What only stood on a subscription that is off says nothing to anybody.
            if heard_of(*was) != heard_of(*made) {
                asked.push(Asked {
                    output: *output,
                    to: None,
                    result,
                    matched: source_match::NONE,
                });
            }
        }
        let edit = undone(&self.patch, undo, &back, &|n| self.resolver.is_announced(n))
            .and_then(|copy| {
                let outputs = moved(&self.patch, &copy).into_iter().map(|(o, ..)| o);
                let played = self.patch.played_in(&copy, outputs);
                self.patch.edited(copy, played)
            })
            .map_err(Refused::from);
        let name = undo.name.clone();
        let of = entry!(Info, Control, " (Undo)");
        let id = match self.take_and_keep(now_ms, unix_ms, take, &name, edit, of) {
            Ok(id) => id,
            Err(e) if is_no_room(&e) => {
                let stopped = asked.iter_mut().filter(|a| a.result == take_result::DONE);
                stopped.for_each(|a| a.result = take_result::NO_ROOM);
                return Ok(refused(asked));
            }
            Err(e) => return Err(e.into()),
        };
        Ok(TakeAnswerEntry {
            format: FORMAT,
            applied: asked.iter().any(|a| a.result == take_result::DONE),
            undo: id,
            results: asked.iter().map(Asked::answer).collect(),
        })
    }

    /// The Undos, as entries in the list of sets, the newest last.
    pub fn undo_heads(&self) -> Vec<SetHeadEntry> {
        let all = self.takes.undos.iter();
        all.map(|u| self.undo_entry(u).head()).collect()
    }

    /// The Undo of this ID, as a set.
    pub fn undo_set(&self, id: &[u8; 16]) -> Option<SetEntry> {
        let u = self.takes.undos.iter().find(|u| u.id == *id)?;
        Some(self.undo_entry(u))
    }

    fn undo_entry(&self, u: &Undo) -> SetEntry {
        let mut sends: Vec<SetSendEntry> = Vec::new();
        let mut send = |on: On, of: &[Subscription]| {
            let (id, channel) = heard_of(on)?;
            let s = of.iter().find(|s| s.id == id).or(self.patch.get(id))?;
            let e = self.send_entry(s);
            let at = sends.iter().position(|x| *x == e).unwrap_or_else(|| {
                sends.push(e);
                sends.len() - 1
            });
            Some((at as u16, channel))
        };
        let changed = |l: &&(u16, On, On)| heard_of(l.1) != heard_of(l.2);
        let lines: Vec<_> = u
            .lines
            .iter()
            .filter(changed)
            .map(|(output, was, made)| {
                let line = SetLine::Undo {
                    output: *output,
                    source: send(*was, &u.before),
                    made: send(*made, &u.made),
                };
                line.entry()
            })
            .collect();
        let output = |l: &(u16, On, On)| SetOutputEntry {
            number: l.0,
            name: self.patch.output_name(l.0).unwrap_or_default().to_string(),
        };
        SetEntry {
            format: FORMAT,
            id: u.id,
            edit: u.id,
            name: u.name.clone(),
            saved_at: crate::history::face_time(0, u.unix_ms).into(),
            saved_by: u.by.clone(),
            flags: set_flags::UNDO,
            take: u.take,
            sends,
            devices: vec![SetDeviceEntry {
                device_id: self.identity.aid,
                name: self.patch.name.clone(),
                location: self.patch.location.clone(),
                outputs: u.lines.iter().filter(changed).map(output).collect(),
                lines,
            }],
            ..SetEntry::default()
        }
    }

    /// What a subscription is to, as a set names it.
    fn send_entry(&self, s: &Subscription) -> SetSendEntry {
        let device_id = id_bytes(unit_of(s).device.as_deref());
        let session = session_of(s).filter(|x| x.1 != 0);
        let own = device_id != [0; 16] && device_id == self.identity.aid;
        let mut sends = self.patch.sends.iter();
        let its = sends.find(|x| own && Some(x.session_id) == session.map(|s| s.1));
        let device = self.engines.iter().find(|e| e.aid == device_id);
        let device_name = match device.filter(|_| device_id != [0; 16]) {
            Some(e) => e.name.clone(),
            None if own => self.patch.name.clone(),
            None => String::new(),
        };
        SetSendEntry {
            device_id,
            device_name,
            uid: its.map_or(String::new(), |x| x.uid.clone()),
            name: s.name.clone(),
            origin: session.map_or(String::new(), |x| x.0.to_string()),
            session_id: session.map_or(0, |x| x.1),
            channels: Vec::new(),
        }
    }
}

impl Core {
    /// Reads the sets kept beside the patch file: `--read-only`, then kept in memory only;
    /// `--pinned`, none is saved.
    pub fn open_sets(&mut self, unix_ms: u64) {
        let dir = crate::sets::folder(self.store.path());
        let mode = self.store.store_mode();
        let (mut kept, said) = crate::sets::Kept::open(dir, mode == Mode::Pinned);
        if mode == Mode::ReadOnly {
            kept.in_memory();
        }
        self.takes.sets = kept;
        for why in said {
            self.say(unix_ms, 0, entry!(Warn, File, "{}", line::other(why)));
        }
    }

    /// The list of sets: those kept, the marks of deleted ones, and the Undos, with its number.
    pub fn set_heads(&self) -> (u32, Vec<SetHeadEntry>) {
        let mut all: Vec<SetHeadEntry> = self.takes.sets.all().map(SetEntry::head).collect();
        all.extend(self.undo_heads());
        (self.takes.number, all)
    }

    /// One set, or an Undo.
    pub fn set(&self, id: &[u8; 16]) -> Option<SetEntry> {
        let kept = self.takes.sets.get(id).cloned();
        kept.or_else(|| self.undo_set(id))
    }

    /// Keeps a set, or the mark of a deleted one, as the face has checked it.
    pub fn put_set(&mut self, unix_ms: u64, set: SetEntry) -> Result<(), crate::sets::PutError> {
        let name = set.name.clone();
        let deleted = set.flags & set_flags::DELETED != 0;
        if !self.takes.sets.put(set)? {
            return Ok(());
        }
        let line = match deleted {
            true => entry!(Info, Control, "a set was deleted"),
            false => entry!(Info, Control, "set {} saved", line::name(&name)),
        };
        self.say(unix_ms, 0, line);
        self.sets_changed();
        Ok(())
    }

    /// The lines of this engine in a set it keeps, and the set's name: its device by its ID, else
    /// one with no ID known by this engine's name.
    fn own_lines(&self, set: &[u8; 16]) -> Option<(String, Vec<TakeLineEntry>)> {
        let set = self.takes.sets.get(set)?;
        let own = |d: &&SetDeviceEntry| d.device_id == self.identity.aid;
        let by_name = |d: &&SetDeviceEntry| d.device_id == [0; 16] && d.name == self.patch.name;
        let devices = || set.devices.iter();
        let device = devices().find(own).or_else(|| devices().find(by_name))?;
        let line = |l: &SetLineEntry| {
            let SetLine::Route { output, source } = l.read()? else {
                return None;
            };
            let to = source.map(|(send, channel)| {
                let send = set.sends.get(usize::from(send))?;
                Some(send.channel(channel))
            });
            Some(TakeLineEntry {
                output,
                to: to.unwrap_or(Some(SourceKey::default()))?,
                ..TakeLineEntry::default()
            })
        };
        let lines = device.lines.iter().filter_map(line).collect();
        Some((set.name.clone(), lines))
    }

    /// The list of sets is another now.
    fn sets_changed(&mut self) {
        self.takes.number = self.takes.number.wrapping_add(1);
        self.notices.push(Notice::Sets);
    }
}

impl Asked {
    fn answer(&self) -> TakeResultEntry {
        TakeResultEntry {
            output: self.output,
            result: self.result,
            matched: self.matched,
        }
    }
}

/// Nothing was done: what stands against it, and the other lines as not done.
fn refused(asked: Vec<Asked>) -> TakeAnswerEntry {
    let results = asked.into_iter().map(|a| TakeResultEntry {
        result: match a.result {
            take_result::DONE => take_result::NOT_DONE,
            why => why,
        },
        ..a.answer()
    });
    TakeAnswerEntry {
        format: FORMAT,
        applied: false,
        undo: [0; 16],
        results: results.collect(),
    }
}

fn is_no_room(e: &Refused) -> bool {
    use PatchError::TooMany;
    matches!(
        e,
        Refused::NoRoom { .. } | Refused::Held { .. } | Refused::Patch(TooMany(_))
    )
}

/// 16 bytes by chance, never zeros.
pub(crate) fn new_id() -> [u8; 16] {
    let n = u128::from(random_u64()) << 64 | u128::from(random_u64());
    n.max(1).to_be_bytes()
}

/// `patch` with the outputs in `back` on what they were on before the Take, the subscriptions
/// themselves as they were: one that is gone is made again as it was, with a new ID (an ID is
/// never used twice), and one that the Take turned on is off again when nobody has put anything
/// else on it.
fn undone(
    patch: &Patch,
    undo: &Undo,
    back: &[(u16, On)],
    announced: &dyn Fn(&str) -> bool,
) -> Result<Patch, PatchError> {
    let mut copy = patch.clone();
    let was = |id: u32| undo.before.iter().find(|s| s.id == id);
    for s in &mut copy.subscriptions {
        s.map.retain(|m| back.iter().all(|(o, _)| *o != m.output));
    }
    // Where each is now, by the ID it had; and those made again.
    let mut now: BTreeMap<u32, u32> = BTreeMap::new();
    let mut remade = Vec::new();
    for (output, on) in back {
        let Some((id, channel, _)) = *on else {
            continue;
        };
        let old = was(id);
        let there = |s: &Subscription| old.is_none_or(|o| is_still(o, s));
        let known = now.get(&id).copied();
        let known = known.or_else(|| copy.get(id).filter(|s| there(s)).map(|s| s.id));
        let target = match (known, old) {
            (Some(t), _) => t,
            (None, None) => return Err(PatchError::UnknownId(id)),
            (None, Some(old)) => {
                let new = copy.next_id();
                let more = old.paths.len().max(1) as u32 - 1;
                let last = new.checked_add(more).filter(|_| copy.last_id != u32::MAX);
                let last = last.ok_or(PatchError::TooMany(copy.profile.subscriptions()))?;
                let mut s = Subscription {
                    id: new,
                    map: Vec::new(),
                    ..old.clone()
                };
                for (endpoint, p) in (new..=last).zip(&mut s.paths) {
                    p.endpoint = endpoint;
                }
                remade.push(new);
                copy.last_id = last;
                copy.subscriptions.push(s);
                new
            }
        };
        now.insert(id, target);
        let s = copy.get_mut(target).expect("it is there");
        s.map.push(MapEntry {
            output: *output,
            channel,
        });
    }
    let touched = |s: &&Subscription| now.contains_key(&s.id) || s.map.is_empty();
    for old in undo.before.iter().filter(touched) {
        let id = now.get(&old.id).copied().unwrap_or(old.id);
        let Some(s) = copy.get_mut(id).filter(|s| is_still(old, s)) else {
            continue;
        };
        let place = |m: &MapEntry| old.map.iter().position(|o| o == m);
        s.map.sort_by_key(|m| place(m).unwrap_or(usize::MAX));
        let on = |(_, was): &(u16, On)| was.is_some_and(|w| w.0 == old.id && w.2);
        s.enabled = match s.enabled {
            true => old.enabled || s.map.iter().any(|m| place(m).is_none()),
            false => back.iter().any(on),
        };
    }
    // One left with no output goes, as after any click; but not one that had none before.
    let idle = |id: u32| {
        let empty = |s: &Subscription| s.map.is_empty();
        was(id).is_some_and(empty) || patch.get(id).is_some_and(empty)
    };
    let stays = |s: &Subscription| s.follow == Some(Follow::Sdp) && !announced(&s.name);
    copy.subscriptions
        .retain(|s| !s.map.is_empty() || stays(s) || idle(s.id));
    // One made again keeps its redundant set, unless another has it by now.
    for id in remade {
        let set = copy.get(id).map_or(0, |s| s.redundant_set);
        let clash = |x: &Subscription| x.id != id && x.redundant_set == set;
        if set != 0 && copy.subscriptions.iter().any(clash) {
            let free = copy.free_set();
            if let Some(s) = copy.get_mut(id) {
                s.redundant_set = free;
            }
        }
    }
    Ok(copy)
}
