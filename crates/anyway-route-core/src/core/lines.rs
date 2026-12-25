// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The core's Dante lines ([`crate::dante`]): the document they are kept in, a send for each, a
//! subscription for each source, and what each channel carries from now on. Nothing of it runs
//! until the program says so ([`Core::carry_lines`]).
//!
//! The document says what a person chose; all else follows from it at every pass
//! ([`Core::follow_lines`]). A source is received once: by the person's own subscription to that
//! stream where it may stand for it ([`may_share`]), else by one the core holds in memory, which is
//! in no file and no endpoint, and goes with the last route that uses it.

use super::*;
use crate::dante::document::{
    Avoid, Computer, Document, Holds, Id, Line, LineError, Receiver, Source as LineSource, RULES,
};
use crate::dante::line::{
    may_share, names_another_leader, names_our_leader, seen, source_state, LineClock, Received,
    ReceiverState, Seen, SourceState, GONE_MS, LOOK_FIRST_MS,
};
use crate::dante::store::{DanteStore, Loaded as LinesLoaded};
use crate::patch::PathEntry;
use crate::resolve::Heard;
use crate::send_state::{LineRoutes, SendClock};

/// The IDs of the lines' sends, and of the subscriptions held for them: far above those of a
/// patch, whose file and endpoints they are not in.
const LINE_IDS: u32 = 0x4000_0000;
const SOURCE_IDS: u32 = 0x5000_0000;

/// How long a routed channel is silent before that is an alert: a source that has just been
/// routed, or whose session starts again, has its time to come.
const LINE_SILENT_MS: u64 = 7_000;

pub(super) fn is_source_id(id: u32) -> bool {
    id >= SOURCE_IDS
}

/// What a source is received by, and its clock as its session says.
#[derive(Clone, Debug, Default)]
struct SourceClock {
    ptp: Option<bool>,
    /// The session (origin and ID) that has named the line's leader. Another unit of the name that
    /// takes over is not on its way to a new leader with it.
    named_ours: Option<(Ipv4Addr, u64)>,
    /// Since when it has named another.
    other_since_ms: Option<u64>,
}

struct SeenReceiver {
    state: ReceiverState,
    /// When it was last found, for this run.
    seen: Option<(u64, u64)>,
    /// The name it was found under first, once it has another.
    was: Option<String>,
}

pub(super) struct Lines {
    own: Id,
    store: DanteStore,
    doc: Option<Document>,
    /// Why no line is sent and none changed, where the file is not this program's to touch.
    not_read: Option<String>,
    since_ms: u64,
    /// The send of each line that is sent.
    sends: BTreeMap<Id, u32>,
    /// The subscription of each source, by the stream's name.
    sources: BTreeMap<String, u32>,
    clocks: BTreeMap<u32, SourceClock>,
    /// The PTP leader last known, and when it took the place of another.
    leader: Option<[u8; 8]>,
    leader_since_ms: Option<u64>,
    next_send: u32,
    next_source: u32,
    /// What the runner was last told of each line's channels.
    told: BTreeMap<u32, Vec<Option<(u32, u16)>>>,
    /// What each line's channels do, and since when one that has a source is silent.
    channels: BTreeMap<Id, Vec<SourceState>>,
    silent_since: BTreeMap<(Id, u16), u64>,
    receivers: BTreeMap<Id, SeenReceiver>,
    /// Learned and not saved yet; when the file was last written.
    unsaved: bool,
    saved_ms: Option<u64>,
    save_failing: bool,
}

/// The lines as a controller reads them.
#[derive(Clone, Debug, PartialEq)]
pub struct LinesNow<'a> {
    /// None before the first line.
    pub document: Option<&'a Document>,
    /// Why this engine sends none of them.
    pub why_not: Option<String>,
    pub lines: Vec<LineNow<'a>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LineNow<'a> {
    pub line: &'a Line,
    /// Its send's state; None where this engine does not send it.
    pub send: Option<&'a SendState>,
    /// Who else sends to its address, and whether it is sent all the same.
    pub shared: Option<(Ipv4Addr, bool)>,
    /// Each channel's state, and why it is silent.
    pub channels: Vec<(SourceState, Option<String>)>,
    pub receiver: ReceiverState,
}

impl From<LineError> for Refused {
    fn from(e: LineError) -> Refused {
        Refused::Line(e)
    }
}

impl Lines {
    /// Why this engine sends no line; None where it does.
    fn why_not(&self) -> Option<String> {
        if let Some(why) = &self.not_read {
            return Some(why.clone());
        }
        let doc = self.doc.as_ref()?;
        if doc.chain.rules != RULES {
            return Some(format!(
                "the Dante lines are made by rules {}, which this version does not know: it sends none",
                doc.chain.rules
            ));
        }
        if !doc.is_carried_by(self.own) {
            let who = &doc.chain.computers[0];
            let who = match who.name.as_str() {
                "" => who.id.to_string(),
                name => name.to_string(),
            };
            return Some(format!("{who} carries the Dante lines"));
        }
        None
    }
}

impl Core {
    /// Carries Dante lines from here on, as `dante.toml` beside the patch file says. To be called
    /// once the engine has its device ID ([`Core::set_identity`]).
    pub fn carry_lines(&mut self, now_ms: u64, unix_ms: u64) {
        let own = Id(self.identity.aid);
        let mut store = DanteStore::beside(self.store.path(), self.store.store_mode());
        let mut not_read = None;
        let mut alert = None;
        let mut mended = false;
        let mut doc = match store.load() {
            LinesLoaded::Absent => None,
            LinesLoaded::Document(d) => Some(*d),
            LinesLoaded::Recovered(d, why) => {
                alert = Some(format!(
                    "{why}; the copy before it is used, so the last change may be lost"
                ));
                mended = true;
                Some(*d)
            }
            LinesLoaded::Lost(why) => {
                alert = Some(format!(
                    "{why}; the lines are lost, and their receivers are to be subscribed to new ones"
                ));
                None
            }
            LinesLoaded::NotRead(why) => {
                let why = format!("{why}: no Dante line is sent, and none can be changed");
                alert = Some(why.clone());
                not_read = Some(why);
                None
            }
        };
        if let Some(d) = doc.as_mut().filter(|d| d.own_id != Some(own)) {
            // The folder came from another computer: this one is not that one.
            let was = d.own_id.replace(own);
            mended = true;
            if was.is_some() && !d.is_carried_by(own) {
                self.say(unix_ms, 0, "the Dante lines here were kept by another computer: this one sends none of them until it is chosen to");
            }
        }
        if let Some(detail) = alert {
            let change = self.health.stand(AlertKind::LinesFile, unix_ms, detail);
            self.take_change(unix_ms, change);
        }
        self.lines = Some(Box::new(Lines {
            own,
            store,
            doc,
            not_read,
            since_ms: now_ms,
            sends: BTreeMap::new(),
            sources: BTreeMap::new(),
            clocks: BTreeMap::new(),
            leader: None,
            leader_since_ms: None,
            next_send: LINE_IDS,
            next_source: SOURCE_IDS,
            told: BTreeMap::new(),
            channels: BTreeMap::new(),
            silent_since: BTreeMap::new(),
            receivers: BTreeMap::new(),
            unsaved: mended,
            saved_ms: None,
            save_failing: false,
        }));
        self.follow_lines(now_ms, unix_ms);
    }

    /// One change by a person: made in a copy, saved, and only then in force.
    fn edit_lines<T>(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        edit: impl FnOnce(&mut Document, Id) -> Result<T, LineError>,
    ) -> Result<T, Refused> {
        if self.store.store_mode() == Mode::Pinned {
            return Err(Refused::Pinned);
        }
        let l = self.lines.as_mut().ok_or(LineError::NotHere)?;
        if let Some(why) = &l.not_read {
            return Err(LineError::Newer(why.clone()).into());
        }
        let mut copy = l.doc.clone().ok_or(LineError::UnknownLine)?;
        let out = edit(&mut copy, l.own)?;
        if Some(&copy) != l.doc.as_ref() {
            l.store
                .save(&copy)
                .map_err(|e| Refused::NotSaved(e.to_string()))?;
            (l.doc, l.unsaved, l.saved_ms) = (Some(copy), false, Some(now_ms));
            self.notices.push(Notice::Lines);
            self.follow_lines(now_ms, unix_ms);
        }
        Ok(out)
    }

    /// A line for this Dante receiver: its number, address and session are made here and never
    /// change. Not in the engine's first [`LOOK_FIRST_MS`], so that another system's numbers are
    /// heard first.
    pub fn add_line(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        receiver: Receiver,
        channels: u16,
    ) -> Result<Id, Refused> {
        let l = self.lines.as_mut().ok_or(LineError::NotHere)?;
        let wait = (l.since_ms + LOOK_FIRST_MS).saturating_sub(now_ms);
        if wait > 0 {
            return Err(LineError::Looking(wait.div_ceil(1_000)).into());
        }
        let origin = self.own_address.filter(|a| !a.is_unspecified());
        let origin = origin.ok_or(LineError::NoAddress)?;
        let mut groups = self.sends.announced_groups();
        groups.extend(self.patch.sends.iter().map(|s| s.group));
        let sessions = self.patch.sends.iter().map(|s| s.session_id).collect();
        let announced: BTreeSet<String> = self
            .resolver
            .names()
            .chain(self.patch.sends.iter().map(|s| s.name.as_str()))
            .map(str::to_string)
            .collect();
        let most = self.patch.profile.lines();
        let name = self.patch.name.clone();
        let first = l.doc.is_none() && l.not_read.is_none();
        if first {
            // Not kept unless the line is.
            l.doc = Some(Document::new(l.own, &name, &mut random_u64));
        }
        let made = self.edit_lines(now_ms, unix_ms, |doc, own| {
            let avoid = Avoid {
                groups,
                sessions,
                name: &|n| announced.contains(n),
            };
            doc.add_line(
                own,
                origin,
                receiver,
                channels,
                most,
                &avoid,
                &mut random_u64,
            )
        });
        if made.is_err() && first {
            if let Some(l) = self.lines.as_mut() {
                l.doc = None;
            }
        }
        let uid = made?;
        self.say_line(unix_ms, uid, |l| {
            format!("{} added for {}", l.name(), l.receiver.name)
        });
        Ok(uid)
    }

    pub fn remove_line(&mut self, now_ms: u64, unix_ms: u64, uid: Id) -> Result<(), Refused> {
        let gone = self.edit_lines(now_ms, unix_ms, |doc, _| doc.remove_line(uid))?;
        self.say(unix_ms, 0, format!("{} removed", gone.name()));
        Ok(())
    }

    /// What a channel of a line carries from now on; None: silence. The source it has, given
    /// again, says that the unit found for it now is the right one, as routing a subscription again
    /// does ([`Resolver::accept`]).
    pub fn route_line(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        uid: Id,
        channel: u16,
        source: Option<LineSource>,
    ) -> Result<(), Refused> {
        let most = self.patch.profile.line_sources();
        let had = |c: &Core| {
            let doc = c.lines.as_ref()?.doc.as_ref()?;
            Some(doc.line(uid)?.route(channel)?.stream.clone())
        };
        // Any of the lines, whatever it is announced as.
        if let Some(s) = &source {
            let mut at = self.resolver.announced_as(&s.stream);
            let groups = self.line_groups();
            if at.any(|a| groups.contains(&a.destination)) {
                return Err(LineError::Loop.into());
            }
        }
        let was = had(self);
        let stream = source.as_ref().map(|s| s.stream.clone());
        let words = match &source {
            Some(s) => format!("{} channel {}", s.stream, s.from),
            None => "nothing".to_string(),
        };
        let changed = self.edit_lines(now_ms, unix_ms, |doc, own| {
            doc.set_route(own, uid, channel, source, most)
        })?;
        if !changed {
            return Ok(());
        }
        self.say_line(unix_ms, uid, |l| {
            format!("{} channel {channel}: {words}", l.name())
        });
        let again = stream.filter(|s| was.as_ref() == Some(s));
        let l = self.lines.as_ref();
        let id = again.and_then(|s| l?.sources.get(&s).copied());
        if let Some(id) = id {
            let acts = self.resolver.accept(now_ms, id);
            self.apply(now_ms, unix_ms, acts);
        }
        Ok(())
    }

    /// A person says that `device`, which answers to the name of a line's receiver now, is its
    /// receiver.
    pub fn accept_line_receiver(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        uid: Id,
        device: Id,
    ) -> Result<(), Refused> {
        let l = self.lines.as_ref().ok_or(LineError::NotHere)?;
        let model = match l.receivers.get(&uid).map(|r| &r.state) {
            Some(ReceiverState::OtherUnit { device: d, model }) if *d == device => model.clone(),
            _ => return Err(LineError::NotThatOne.into()),
        };
        self.edit_lines(now_ms, unix_ms, |doc, own| {
            doc.accept_receiver(own, uid, device, &model, unix_ms)
        })?;
        // What was seen of the one before is not its.
        if let Some(l) = &mut self.lines {
            l.receivers.remove(&uid);
        }
        self.follow_lines(now_ms, unix_ms);
        self.say_line(unix_ms, uid, |l| {
            format!("{}: another unit accepted as {}", l.name(), l.receiver.name)
        });
        Ok(())
    }

    /// The delay of every line, 5 or 10 ms: each is opened again, with a short gap.
    pub fn set_line_delay(&mut self, now_ms: u64, unix_ms: u64, ms: u16) -> Result<(), Refused> {
        self.edit_lines(now_ms, unix_ms, |doc, own| doc.set_delay(own, ms))?;
        self.say(unix_ms, 0, format!("delay to Dante: {ms} ms"));
        Ok(())
    }

    /// The computer that carries the lines.
    pub fn set_line_carriers(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        computers: Vec<Computer>,
    ) -> Result<(), Refused> {
        let name = computers.first().map(|c| c.name.clone());
        self.edit_lines(now_ms, unix_ms, |doc, own| doc.set_chain(own, computers))?;
        let name = name.unwrap_or_default();
        self.say(unix_ms, 0, format!("Dante lines are carried by {name}"));
        Ok(())
    }

    /// Another computer's copy of the document, joined with this one's; whose holds now.
    pub fn take_lines(&mut self, now_ms: u64, unix_ms: u64, text: &str) -> Result<Holds, Refused> {
        use crate::dante::document::ReadError;
        let given = Document::parse(text).map_err(|e| match e {
            ReadError::Newer(v) => {
                LineError::Newer(format!("version {v} of the Dante lines is not known here"))
            }
            ReadError::Syntax(why) | ReadError::Contradicts(why) => LineError::Unreadable(why),
        })?;
        let l = self.lines.as_mut().ok_or(LineError::NotHere)?;
        let first = l.doc.is_none() && l.not_read.is_none();
        if first {
            // None of its own: it takes the one it is given.
            l.doc = Some(given.clone());
        }
        let own = l.own;
        let taken = self.edit_lines(now_ms, unix_ms, |doc, _| {
            let merged = match first {
                true => Document {
                    own_id: Some(own),
                    ..given.clone()
                },
                false => doc.merge(&given)?,
            };
            let holds = match first {
                true => Holds::Given,
                false => doc.whose(&given, &merged),
            };
            *doc = merged;
            Ok(holds)
        });
        if taken.is_err() && first {
            if let Some(l) = self.lines.as_mut() {
                l.doc = None;
            }
        }
        taken
    }

    #[cfg(test)]
    pub(crate) fn lines_may_be_added(&self, now_ms: u64) -> bool {
        let l = self.lines.as_ref();
        l.is_some_and(|l| now_ms >= l.since_ms + LOOK_FIRST_MS)
    }

    /// The lines with their states; None where the engine does not carry any
    /// ([`Core::carry_lines`]).
    pub fn lines(&self) -> Option<LinesNow<'_>> {
        let l = self.lines.as_ref()?;
        let doc = l.doc.as_ref();
        let of = |line| self.line_now(l, line);
        Some(LinesNow {
            document: doc,
            why_not: l.why_not(),
            lines: doc.map_or_else(Vec::new, |d| d.lines.iter().map(of).collect()),
        })
    }

    fn line_now<'a>(&'a self, l: &'a Lines, line: &'a Line) -> LineNow<'a> {
        let send = l.sends.get(&line.uid);
        let states = l.channels.get(&line.uid);
        let channels = (1..=line.channels).map(|c| {
            let state = states.and_then(|s| s.get(usize::from(c) - 1)).copied();
            let state = state.unwrap_or(SourceState::Unknown);
            let route = line.route(c);
            let why = route.and_then(|r| self.why_silent(l, &r.stream, r.from, state));
            (state, why)
        });
        LineNow {
            line,
            send: send.and_then(|id| self.sends.state(*id)),
            shared: send.and_then(|id| self.sends.line_shared(*id)),
            channels: channels.collect(),
            receiver: l
                .receivers
                .get(&line.uid)
                .map_or(ReceiverState::Unknown, |r| r.state.clone()),
        }
    }

    /// Why a line's channel whose source is `stream` is silent.
    fn why_silent(&self, l: &Lines, stream: &str, from: u16, s: SourceState) -> Option<String> {
        Some(match s {
            SourceState::Unknown | SourceState::None | SourceState::Sent => return None,
            SourceState::NoChannel => format!("{stream} has no channel {from} now"),
            SourceState::OtherClock => format!("Different clocks: {stream}, {}", self.patch.name),
            SourceState::NoClock => format!("{stream} is not timed by PTP"),
            SourceState::Loop => format!("{stream} is a Dante line itself"),
            SourceState::Silent => {
                let state = l
                    .sources
                    .get(stream)
                    .and_then(|id| self.resolver.state(*id));
                let told = state.and_then(|st| not_played(stream, st));
                told.unwrap_or_else(|| match state.map(|st| st.fine) {
                    Some(Fine::Conflict) => format!("two sources are named {stream}"),
                    Some(Fine::FormatMismatch) => format!("{stream}: format mismatch"),
                    _ => format!("{stream}: no packets"),
                })
            }
        })
    }

    /// Who was heard sending to a line's address in one window of listening
    /// ([`SendAction::Listen`]).
    pub fn line_heard(&mut self, now_ms: u64, unix_ms: u64, id: u32, heard: &[Heard]) {
        let ours: Vec<Ipv4Addr> = self.own_address.into_iter().collect();
        let acts = self.sends.line_heard(now_ms, id, &ours, heard);
        self.apply_sends(unix_ms, acts);
        self.follow_lines(now_ms, unix_ms);
    }

    /// A report on a source's session, for its clock.
    pub(super) fn line_source_report(&mut self, id: u32, report: &Report) {
        if let Some(l) = &mut self.lines {
            if l.sources.values().any(|s| *s == id) {
                l.clocks.entry(id).or_default().ptp = report.ptp;
            }
        }
    }

    fn line_groups(&self) -> BTreeSet<Ipv4Addr> {
        let doc = self.lines.as_ref().and_then(|l| l.doc.as_ref());
        doc.iter()
            .flat_map(|d| d.lines.iter().map(|l| l.group))
            .collect()
    }

    fn say_line(&mut self, unix_ms: u64, uid: Id, words: impl FnOnce(&Line) -> String) {
        let doc = self.lines.as_ref().and_then(|l| l.doc.as_ref());
        if let Some(line) = doc.and_then(|d| d.line(uid)).map(words) {
            self.say(unix_ms, 0, line);
        }
    }

    /// Brings everything that follows from the document up to date: the sends, the sources, what
    /// each channel carries, the receivers and the alerts. Asks nothing of the runner that it has
    /// been asked already.
    pub(super) fn follow_lines(&mut self, now_ms: u64, unix_ms: u64) {
        // Away while it runs: what the resolver answers comes back here only once.
        let Some(mut l) = self.lines.take() else {
            return;
        };
        self.learn_sources(&mut l, unix_ms);
        let sent: Vec<Line> = self.lines_sent(&l);
        self.follow_sends(&mut l, &sent, now_ms, unix_ms);
        self.follow_sources(&mut l, &sent, now_ms, unix_ms);
        self.learn_sources(&mut l, unix_ms);
        self.follow_routes(&mut l, &sent, now_ms);
        self.follow_receivers(&mut l, now_ms, unix_ms);
        self.line_alerts(&l, &sent, now_ms, unix_ms);
        self.save_learned(&mut l, now_ms, unix_ms);
        self.lines = Some(l);
    }

    /// The lines this engine sends: those of the document in its order, where it carries them, as
    /// many as it takes, and of two at one address the first.
    fn lines_sent(&self, l: &Lines) -> Vec<Line> {
        let Some(doc) = l.doc.as_ref().filter(|_| l.why_not().is_none()) else {
            return Vec::new();
        };
        let mine = |line: &&Line| {
            let at = |s: &SendStream| (s.group, s.port) == (line.group, line.port);
            !doc.shares_address(line) && !self.patch.sends.iter().any(at)
        };
        let most = self.patch.profile.lines();
        doc.lines.iter().filter(mine).take(most).cloned().collect()
    }

    fn follow_sends(&mut self, l: &mut Lines, sent: &[Line], now_ms: u64, unix_ms: u64) {
        let delay = l.doc.as_ref().map_or(0, |d| d.chain.delay_ms);
        for line in sent {
            let next = l.next_send;
            let id = *l.sends.entry(line.uid).or_insert(next);
            l.next_send += u32::from(id == next);
            self.line_names.insert(id, line.name());
            let acts = self.sends.upsert_line(now_ms, id, line, delay);
            self.apply_sends(unix_ms, acts);
        }
        let over: Vec<(Id, u32)> = l
            .sends
            .iter()
            .filter(|(uid, _)| !sent.iter().any(|s| s.uid == **uid))
            .map(|(uid, id)| (*uid, *id))
            .collect();
        for (uid, id) in over {
            let gone = l.doc.as_ref().is_none_or(|d| d.line(uid).is_none());
            let acts = self.sends.end_line(id, gone);
            self.apply_sends(unix_ms, acts);
            l.sends.remove(&uid);
            self.line_names.remove(&id);
            l.told.remove(&id);
            l.receivers.remove(&uid);
            self.line_alerts_end(id, unix_ms);
        }
    }

    /// One subscription for each stream that a channel of a line sent carries.
    fn follow_sources(&mut self, l: &mut Lines, sent: &[Line], now_ms: u64, unix_ms: u64) {
        let most = self.patch.profile.line_sources();
        let mut wanted: BTreeMap<String, u32> = BTreeMap::new();
        let mut new: Vec<Subscription> = Vec::new();
        let mut alone = 0;
        for r in sent.iter().flat_map(|line| &line.routes) {
            if wanted.contains_key(&r.stream) {
                continue;
            }
            let doc = l.doc.as_ref();
            let (unit, sdp) = doc.map(|d| d.known_of(&r.stream)).unwrap_or_default();
            // The one it has, where that may still stand for it.
            let has = l.sources.get(&r.stream).copied();
            let shares = |s: &&Subscription| {
                // One that knows no unit yet would make the line forget the one accepted.
                let knows = unit.is_none() || s.identity.is_some() || has == Some(s.id);
                knows && !self.running.holds(s.id) && may_share(s, &r.stream, unit.as_deref())
            };
            let mut own = self.patch.subscriptions.iter().filter(shares);
            let own = own
                .clone()
                .find(|s| Some(s.id) == has)
                .or_else(|| own.next());
            let id = match (own, has.filter(|id| is_source_id(*id))) {
                (Some(s), _) => s.id,
                // Joined copies of the document may ask for more than an edit could.
                (None, _) if alone >= most => continue,
                (None, Some(id)) => {
                    alone += 1;
                    id
                }
                (None, None) => {
                    alone += 1;
                    let id = l.next_source;
                    l.next_source += 1;
                    new.push(Subscription {
                        id,
                        label: String::new(),
                        name: r.stream.clone(),
                        identity: unit.clone(),
                        enabled: true,
                        follow: Some(Follow::Name),
                        last_ptp: true,
                        redundant_set: 0,
                        map: Vec::new(),
                        paths: vec![PathEntry { endpoint: id, sdp }],
                    });
                    id
                }
            };
            wanted.insert(r.stream.clone(), id);
        }
        if wanted == l.sources {
            return;
        }
        let was = std::mem::replace(&mut l.sources, wanted);
        let ids: BTreeSet<u32> = l.sources.values().copied().collect();
        let acts = self.resolver.set_for_lines(now_ms, &ids);
        self.apply(now_ms, unix_ms, acts);
        for sub in new {
            let acts = self.resolver.upsert(now_ms, &sub);
            self.apply(now_ms, unix_ms, acts);
        }
        for id in was.into_values().filter(|id| !ids.contains(id)) {
            l.clocks.remove(&id);
            if is_source_id(id) {
                let acts = self.resolver.remove(now_ms, id);
                self.apply(now_ms, unix_ms, acts);
                self.audio.remove(&id);
            }
        }
    }

    /// Writes what the resolver learned of the sources into their routes: from the subscriptions
    /// held for lines alone as it says it, and from a person's own as the patch has it.
    fn learn_sources(&mut self, l: &mut Lines, unix_ms: u64) {
        let name = |l: &Lines, id: u32| {
            let mut all = l.sources.iter();
            all.find(|(_, s)| **s == id).map(|(n, _)| n.clone())
        };
        for act in std::mem::take(&mut self.source_acts) {
            match act {
                Action::Remember {
                    id, sdp, identity, ..
                } => {
                    if let Some((n, doc)) = name(l, id).zip(l.doc.as_mut()) {
                        l.unsaved |= doc.learn_source(&n, identity.as_deref(), Some(&sdp));
                    }
                }
                Action::Say { id, line } => {
                    if let Some(n) = name(l, id) {
                        self.say(unix_ms, 0, format!("for the Dante lines, {n}: {line}"));
                    }
                }
                Action::Changed { .. } => self.notices.push(Notice::Lines),
                _ => {}
            }
        }
        for (n, id) in &l.sources {
            if let Some((s, doc)) = self.patch.get(*id).zip(l.doc.as_mut()) {
                let sdp = s.paths.first().and_then(|p| p.sdp.as_deref());
                let unit = s.identity.as_deref().unwrap_or_default();
                l.unsaved |= doc.learn_source(n, Some(unit), sdp);
            }
        }
    }

    fn line_clock(&self) -> LineClock {
        LineClock {
            domain: match self.sends.clock_rule() {
                SendClock::Ptp { domain } => domain,
                SendClock::Own => 0,
            },
            leader: self.clock.leader.as_deref().and_then(guards::identity),
            leader_ms: None,
        }
    }

    /// What each channel of each line carries now, told to the runner where it changed.
    fn follow_routes(&mut self, l: &mut Lines, sent: &[Line], now_ms: u64) {
        let mut clock = self.line_clock();
        if clock.leader.is_some() && clock.leader != l.leader {
            if l.leader.is_some() {
                l.leader_since_ms = Some(now_ms);
            }
            l.leader = clock.leader;
        }
        clock.leader_ms = l.leader_since_ms.map(|t| now_ms.saturating_sub(t));
        let groups: BTreeSet<Ipv4Addr> = l
            .doc
            .iter()
            .flat_map(|d| d.lines.iter().map(|l| l.group))
            .collect();
        for id in l.sources.values() {
            let c = l.clocks.entry(*id).or_default();
            let received = self.resolver.state(*id).map(|s| s.fine) == Some(Fine::Receiving);
            match self.resolver.described_by_sender(*id) {
                None => *c = SourceClock::default(),
                // One that comes back after a silence is judged by what it says then.
                Some(_) if !received => (c.named_ours, c.other_since_ms) = (None, None),
                Some(s) if names_another_leader(&s.ref_clock, clock) => {
                    c.other_since_ms.get_or_insert(now_ms);
                }
                Some(s) => {
                    // Nothing of it counts any more once it has been in another domain.
                    let ours = names_our_leader(&s.ref_clock, clock);
                    c.named_ours = ours.then_some((s.origin, s.session_id));
                    c.other_since_ms = None;
                }
            }
        }
        let mut now = BTreeMap::new();
        for line in sent {
            let mut states = Vec::new();
            let mut carries = Vec::new();
            for channel in 1..=line.channels {
                let of = line.route(channel).map(|r| {
                    let id = l.sources.get(&r.stream).copied();
                    let state = id.and_then(|id| self.resolver.state(id));
                    let c = id.and_then(|id| l.clocks.get(&id)).cloned();
                    let c = c.unwrap_or_default();
                    let listens = id.is_none_or(|id| self.resolver.is_listening(id));
                    let stream = id.and_then(|id| self.resolver.joined(id)).map(|(s, _)| s);
                    let its = id.and_then(|id| self.resolver.described_by_sender(id));
                    let received = Received {
                        fine: state.map_or(Fine::Missing, |s| s.fine),
                        stream: stream.filter(|_| !listens),
                        clock: its.map(|s| &s.ref_clock),
                        ptp: c.ptp,
                        other_leader_ms: c
                            .other_since_ms
                            .filter(|_| {
                                let its = its.map(|s| (s.origin, s.session_id));
                                its.is_some() && its == c.named_ours
                            })
                            .map(|t| now_ms.saturating_sub(t)),
                    };
                    let (s, on) = source_state(&received, r.from, clock, &|a| groups.contains(&a));
                    (s, id.filter(|_| on).map(|id| (id, r.from)))
                });
                let (state, carried) = of.unwrap_or((SourceState::None, None));
                let key = (line.uid, channel);
                match state {
                    SourceState::None | SourceState::Sent => {
                        l.silent_since.remove(&key);
                    }
                    _ => {
                        l.silent_since.entry(key).or_insert(now_ms);
                    }
                }
                states.push(state);
                carries.push(carried);
            }
            let id = l.sends[&line.uid];
            // Silent at first: that needs no telling.
            let was = l.told.get(&id);
            let silent = was.is_none() && carries.iter().all(Option::is_none);
            if !silent && was != Some(&carries) {
                l.told.insert(id, carries.clone());
                self.send_actions.push(SendAction::Routes(LineRoutes {
                    line: id,
                    channels: carries,
                }));
            }
            now.insert(line.uid, states);
        }
        l.silent_since
            .retain(|(uid, c), _| now.get(uid).is_some_and(|s| usize::from(*c) <= s.len()));
        if now != l.channels {
            l.channels = now;
            self.notices.push(Notice::Lines);
        }
    }

    fn follow_receivers(&mut self, l: &mut Lines, now_ms: u64, unix_ms: u64) {
        let Some(doc) = l.doc.as_mut() else {
            return;
        };
        let mut changed = false;
        let lines: Vec<(Id, Receiver)> = doc
            .lines
            .iter()
            .map(|l| (l.uid, l.receiver.clone()))
            .collect();
        for (uid, receiver) in lines {
            let r = l.receivers.entry(uid).or_insert(SeenReceiver {
                state: ReceiverState::Unknown,
                seen: None,
                was: None,
            });
            let found = seen(&receiver, &self.engines);
            if found != Seen::No {
                r.seen = Some((now_ms, unix_ms));
            }
            let state = match found {
                Seen::Itself(name) => {
                    if name != receiver.name {
                        r.was.get_or_insert(receiver.name.clone());
                        l.unsaved |= doc.learn_receiver(uid, name);
                    }
                    match r.was.clone().filter(|w| w != name) {
                        Some(was) => ReceiverState::Renamed { was },
                        None => ReceiverState::Here,
                    }
                }
                Seen::Other(device) => ReceiverState::OtherUnit {
                    device,
                    // Dante's DNS-SD as the engine lists it gives none.
                    model: String::new(),
                },
                Seen::ByName => ReceiverState::ByNameOnly,
                Seen::No => {
                    let last = r.seen.map_or(l.since_ms, |(at, _)| at);
                    match now_ms.saturating_sub(last) >= GONE_MS {
                        true => ReceiverState::Gone {
                            since_unix_ms: r.seen.map(|(_, unix)| unix),
                        },
                        false => r.state.clone(),
                    }
                }
            };
            if state != r.state {
                r.state = state;
                changed = true;
            }
        }
        if changed {
            self.notices.push(Notice::Lines);
        }
    }

    fn line_alerts(&mut self, l: &Lines, sent: &[Line], now_ms: u64, unix_ms: u64) {
        let mut told = Vec::new();
        for line in sent {
            let (id, name) = (l.sends[&line.uid], line.name());
            let shared = self.sends.line_shared(id).map(|(a, sent)| match sent {
                true => format!("{a} sends to {name}'s address too. {name} goes on, and what its receiver plays is not known: switch the other one off"),
                false => format!("{a} already sends to {name}'s address, so {name} is not sent"),
            });
            let receiver = l.receivers.get(&line.uid).map(|r| &r.state);
            let receiver = receiver
                .filter(|s| matches!(s, ReceiverState::OtherUnit { .. }))
                .and_then(|s| s.words(&line.receiver.name));
            let mut silent: Vec<String> = Vec::new();
            let mut clocks: Vec<String> = Vec::new();
            let states = l.channels.get(&line.uid);
            for (channel, state) in (1u16..).zip(states.into_iter().flatten()) {
                let since = l.silent_since.get(&(line.uid, channel));
                if since.is_none_or(|t| now_ms.saturating_sub(*t) < LINE_SILENT_MS) {
                    continue;
                }
                let Some(r) = line.route(channel) else {
                    continue;
                };
                let why = self.why_silent(l, &r.stream, r.from, *state);
                let of = match state {
                    SourceState::OtherClock | SourceState::NoClock => &mut clocks,
                    _ => &mut silent,
                };
                of.push(format!("channel {channel}: {}", why.unwrap_or_default()));
            }
            let said =
                |of: Vec<String>| (!of.is_empty()).then(|| format!("{name}, {}", of.join("; ")));
            let mut others = self.resolver.announced_as(&name);
            let other = others.find(|s| s.destination != line.group);
            let other =
                other.map(|s| format!("Another system has an {name} too, at {}", s.destination));
            for (kind, detail) in [
                (AlertKind::LineAddressShared, shared),
                (AlertKind::LineReceiver, receiver),
                (AlertKind::LineSilent, said(silent)),
                (AlertKind::LineOtherClock, said(clocks)),
                (AlertKind::LineNameTaken, other),
            ] {
                told.push((kind, id, detail));
            }
        }
        for (kind, id, detail) in told {
            let on = detail.is_some();
            let detail = detail.unwrap_or_default();
            let (changes, moved) = self.health.hold_at(kind, id, on, unix_ms, detail);
            self.take_held(unix_ms, changes, moved);
        }
    }

    /// A line that is sent no more has no alerts.
    fn line_alerts_end(&mut self, id: u32, unix_ms: u64) {
        for kind in [
            AlertKind::LineAddressShared,
            AlertKind::LineReceiver,
            AlertKind::LineSilent,
            AlertKind::LineOtherClock,
            AlertKind::LineNameTaken,
        ] {
            let (changes, moved) = self.health.hold_at(kind, id, false, unix_ms, String::new());
            self.take_held(unix_ms, changes, moved);
        }
    }

    /// Saves what was learned, at most once every [`REMEMBER_SAVE_MS`].
    fn save_learned(&mut self, l: &mut Lines, now_ms: u64, unix_ms: u64) {
        let due = l.saved_ms.is_none_or(|t| now_ms >= t + REMEMBER_SAVE_MS);
        let Some(doc) = l.doc.as_ref().filter(|_| l.unsaved && due) else {
            return;
        };
        l.saved_ms = Some(now_ms);
        match l.store.save(doc) {
            Ok(()) => (l.unsaved, l.save_failing) = (false, false),
            Err(e) if !l.save_failing => {
                l.save_failing = true;
                self.say(
                    unix_ms,
                    0,
                    format!("the Dante lines could not be saved: {e}"),
                );
            }
            Err(_) => {}
        }
    }

    /// The engine stops: what was learned is saved.
    pub(super) fn lines_stopping(&mut self, unix_ms: u64) {
        if let Some(mut l) = self.lines.take() {
            l.saved_ms = None;
            self.save_learned(&mut l, 0, unix_ms);
            self.lines = Some(l);
        }
    }
}
