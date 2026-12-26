// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The core's Dante lines ([`crate::dante`]): the document they are kept in, a send for each, a
//! subscription for each source, and what each channel carries from now on. Nothing of it runs
//! until the program says so ([`Core::carry_lines`]).
//!
//! The document says what a person chose; all else follows from it at every pass
//! ([`Core::follow_lines`]).
//!
//! **Its sources are its own.** Each is received by a subscription the core holds in memory, which is
//! in no file and no endpoint, and goes with the last route that uses it; never by a person's own to
//! the same stream. So nothing a person does with theirs changes what a line carries, and no line
//! changes what they hear. (What a subscription has learned of a silence, of a device refused, lives
//! in it alone: were it shared, switching the person's off would put the refused device on the line.)
//! (They are in a resolver of their own for the same reason.)
//! The price: a stream used by both is received twice, 1.5 MB more for a stereo one, within what the
//! profile counts for the lines; and of two devices with one name each may play another, as two
//! subscriptions may.
//!
//! **Silent is said.** [`Core::remarks`] is the one place that knows, for every line of the document,
//! sent or not, why its receiver hears nothing. The alerts come from there, and what a controller
//! reads.

use super::*;
use crate::dante::document::{
    is_another_unit, is_line_name, is_other_session, Avoid, Computer, Document, Holds, Id, Line,
    LineError, Most, Receiver, Source as LineSource, RULES,
};
use crate::dante::line::{
    names_another_leader, names_our_leader, seen, source_state, LineClock, Received, ReceiverState,
    Seen, SourceState, GONE_MS, LOOK_FIRST_MS,
};
use crate::dante::store::{DanteStore, Loaded as LinesLoaded};
use crate::patch::PathEntry;
use crate::resolve::{Heard, OnLine, StreamClockWhy};
use crate::send_state::{LineRoutes, LineWhy, SendClock};
use crate::unit::Unit;

/// How long a line, or a routed channel, is silent before that is an alert: a source that has just
/// been routed, or whose session starts again, has its time to come.
const LINE_SILENT_MS: u64 = 7_000;
/// How long it sounds again before that is over. What comes and goes is silent in sum.
const LINE_SOUNDS_MS: u64 = 5_000;
/// How long two computers send one line side by side before that is an alert: one gives way.
const LINE_BESIDE_MS: u64 = 15_000;
/// How often a file that could not be read is tried again.
const READ_AGAIN_MS: u64 = 30_000;
/// How often a listing whose clock is in doubt is asked again.
const ASK_AGAIN_MS: u64 = 30_000;
/// The lines an alert names, and the changes it tells, at most.
const NAMED: usize = 6;

/// The subscription a source is received by.
struct SourceSub {
    id: u32,
    /// The unit it goes by, as it was given or has said last.
    unit: Option<String>,
}

/// What a source is received by, and its clock as its session says.
#[derive(Clone, Debug, Default)]
struct SourceClock {
    ptp: Option<bool>,
    why: Option<StreamClockWhy>,
    /// Its description may be an old one, and when it was last asked for again.
    doubted: bool,
    asked_ms: Option<u64>,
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

/// Something to say of a line.
struct Remark {
    /// 0: of the line as a whole.
    channel: u16,
    kind: AlertKind,
    /// It holds for every line of this engine alike.
    all: bool,
    /// The line, or the channel, is silent; else it is sent all the same.
    silent: bool,
    /// How long it holds before it is an alert.
    after_ms: u64,
    why: String,
}

/// A remark that holds, or did a moment ago.
struct Standing {
    /// The channel's source then.
    of: Option<(String, u16)>,
    /// How long it has held, in sum, and for how long not, since.
    held_ms: u64,
    over_ms: u64,
    last: Remark,
}

pub(super) struct Lines {
    own: Id,
    store: DanteStore,
    doc: Option<Document>,
    /// Why no line can be changed, where the file is not this program's to touch. Without a document,
    /// also why none is sent.
    not_read: Option<String>,
    read_again_ms: u64,
    since_ms: u64,
    /// The ID of each line of the document: its send's, and its alerts'.
    ids: BTreeMap<Id, u32>,
    /// The lines that are sent.
    sent: BTreeSet<Id>,
    /// By the stream's name.
    sources: BTreeMap<String, SourceSub>,
    clocks: BTreeMap<u32, SourceClock>,
    /// The PTP leader last known, and when it took the place of another.
    leader: Option<[u8; 8]>,
    leader_since_ms: Option<u64>,
    last_id: u32,
    /// What the runner was last told of each line's channels.
    told: BTreeMap<u32, Vec<Option<(u32, u16)>>>,
    /// What each line's channels do.
    channels: BTreeMap<Id, Vec<SourceState>>,
    receivers: BTreeMap<Id, SeenReceiver>,
    remarks: BTreeMap<(Id, u16), Standing>,
    /// When the remarks were last gone through.
    passed_ms: Option<u64>,
    /// The alerts that stand.
    alerts: BTreeMap<(AlertKind, u32), String>,
    /// What there is to say of the file, until a person changes something here.
    file: Option<String>,
    /// What another computer's document took away, until a person changes something here.
    taken_away: Option<String>,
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
    /// The other computer of the system that sends it, while this one stands by.
    pub standby: Option<Ipv4Addr>,
    /// Why its receiver hears nothing of it, silence included; None where it is sent, by this
    /// computer or another. What may be said of one channel alone stands there.
    pub why: Option<String>,
    /// Each channel's state, and why it is silent, or what is in doubt of what it carries.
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
        let Some(doc) = self.doc.as_ref() else {
            return self.not_read.clone();
        };
        if doc.chain.rules != RULES {
            return Some(format!(
                "the Dante lines are made by rules {}, which this version does not know: it sends none",
                doc.chain.rules
            ));
        }
        if doc.is_carried_by(self.own) {
            return None;
        }
        Some(format!("{} carries the Dante lines", carrier(doc)))
    }

    /// What is in the file, or in the copy before it; and what is to be said of that.
    fn load(&mut self) {
        (self.not_read, self.file) = (None, None);
        self.doc = match self.store.load() {
            LinesLoaded::Absent => None,
            LinesLoaded::Document(d) => Some(*d),
            LinesLoaded::Recovered(d, why) => {
                self.file = Some(format!(
                    "{why}; the copy before it is used, so the last change may be lost"
                ));
                self.unsaved = true;
                Some(*d)
            }
            LinesLoaded::Lost(why) => {
                self.file = Some(why);
                None
            }
            LinesLoaded::NotRead(why, copy) => {
                let then = match copy {
                    Some(_) => "the copy before it is used, and no line can be changed",
                    None => "no Dante line is sent, and none can be changed",
                };
                let why = format!("{why}: {then}");
                (self.not_read, self.file) = (Some(why.clone()), Some(why));
                copy.map(|d| *d)
            }
        };
    }

    fn name_of(&self, id: u32) -> Option<&String> {
        let mut all = self.sources.iter();
        all.find(|(_, s)| s.id == id).map(|(n, _)| n)
    }
}

/// The computer that carries the lines, by name, else by ID.
fn carrier(doc: &Document) -> String {
    let who = &doc.chain.computers[0];
    match who.name.as_str() {
        "" => who.id.to_string(),
        name => name.to_string(),
    }
}

/// A line by its name and its receiver's.
fn named(line: &Line) -> String {
    format!("{} ({})", line.name(), line.receiver.name)
}

/// The first few of `all`, and how many more.
fn first_few(all: &[String]) -> String {
    match all.len() {
        n if n > NAMED => format!("{} and {} more", all[..NAMED].join(", "), n - NAMED),
        _ => all.join(", "),
    }
}

/// What a channel of a line carries, in words.
fn carries(line: &Line, channel: u16) -> String {
    match line.route(channel) {
        Some(r) => format!("{} channel {}", r.stream, r.from),
        None => "nothing".to_string(),
    }
}

/// What a document that was taken changed; and what of that took lines away.
fn changed_by(was: Option<&Document>, now: &Document) -> (Vec<String>, Vec<String>) {
    let (mut said, mut away) = (Vec::new(), Vec::new());
    for line in was.iter().flat_map(|d| &d.lines) {
        let Some(new) = now.line(line.uid) else {
            away.push(format!("{} removed", named(line)));
            continue;
        };
        for c in 1..=line.channels {
            let (a, b) = (carries(line, c), carries(new, c));
            if a != b {
                said.push(format!("{} channel {c}: {b}, was {a}", line.name()));
            }
        }
        if line.receiver.device != new.receiver.device {
            said.push(format!("{} is for another unit", named(line)));
        }
        let kept = |d: &Document| d.kept_lines.iter().filter(|l| l.uid == line.uid).count();
        if was.is_some_and(|d| kept(d) < kept(now)) {
            said.push(format!("{} was changed on both computers", line.name()));
        }
    }
    for line in &now.lines {
        if was.is_none_or(|d| d.line(line.uid).is_none()) {
            said.push(format!("{} added", named(line)));
        }
    }
    if let Some(was) = was {
        if was.chain.delay_ms != now.chain.delay_ms {
            said.push(format!("delay to Dante: {} ms", now.chain.delay_ms));
        }
        if was.chain.computers != now.chain.computers {
            said.push(format!("Dante lines are carried by {}", carrier(now)));
        }
    }
    (said, away)
}

impl Core {
    /// Carries Dante lines from here on, as `dante.toml` beside the patch file says. To be called
    /// once the engine has its device ID ([`Core::set_identity`]).
    pub fn carry_lines(&mut self, now_ms: u64, unix_ms: u64) {
        let own = Id(self.identity.aid);
        let mut l = Box::new(Lines {
            own,
            store: DanteStore::beside(self.store.path(), self.store.store_mode()),
            doc: None,
            not_read: None,
            read_again_ms: now_ms + READ_AGAIN_MS,
            since_ms: now_ms,
            ids: BTreeMap::new(),
            sent: BTreeSet::new(),
            sources: BTreeMap::new(),
            clocks: BTreeMap::new(),
            leader: None,
            leader_since_ms: None,
            last_id: u32::MAX,
            told: BTreeMap::new(),
            channels: BTreeMap::new(),
            receivers: BTreeMap::new(),
            remarks: BTreeMap::new(),
            passed_ms: None,
            alerts: BTreeMap::new(),
            file: None,
            taken_away: None,
            unsaved: false,
            saved_ms: None,
            save_failing: false,
        });
        l.load();
        if let Some(d) = l.doc.as_mut().filter(|d| d.own_id != Some(own)) {
            // The folder came from another computer: this one is not that one.
            let was = d.own_id.replace(own);
            l.unsaved = true;
            if was.is_some() && !d.is_carried_by(own) {
                self.say(unix_ms, 0, "the Dante lines here were kept by another computer: this one sends none of them until it is chosen to");
            }
        }
        self.lines = Some(l);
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
            // Whoever changes something has the lines before them.
            (l.file, l.taken_away) = (None, None);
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
        // It would be in this copy alone, and sent by nobody.
        if let Some(doc) = l.doc.as_ref().filter(|d| !d.is_carried_by(l.own)) {
            return Err(LineError::NotCarrier(carrier(doc)).into());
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
    /// does ([`Resolver::accept`]). Another channel of it says nothing of that.
    pub fn route_line(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        uid: Id,
        channel: u16,
        source: Option<LineSource>,
    ) -> Result<(), Refused> {
        let most = self.patch.profile.line_sources();
        // Any of the lines, whatever it is announced as.
        if let Some(s) = &source {
            let mut at = self.resolver.announced_as(&s.stream);
            let groups = self.line_groups();
            if at.any(|a| groups.contains(&a.destination)) {
                return Err(LineError::Loop.into());
            }
        }
        let words = match &source {
            Some(s) => format!("{} channel {}", s.stream, s.from),
            None => "nothing".to_string(),
        };
        let given = source.clone();
        // Of two devices with one name, a person picked the other one.
        let doc = self.lines.as_ref().and_then(|l| l.doc.as_ref());
        let other = doc.zip(source.as_ref()).is_some_and(|(d, s)| {
            is_other_session(d.known_of(&s.stream).1.as_deref(), s.sdp.as_deref())
        });
        let mut again = false;
        let changed = self.edit_lines(now_ms, unix_ms, |doc, own| {
            let had = doc.line(uid).and_then(|l| l.route(channel));
            let had = had.map(|r| (r.stream.clone(), r.from));
            again = given.is_some_and(|s| had == Some((s.stream, s.from)));
            doc.set_route(own, uid, channel, source.clone(), most)
        })?;
        if !changed {
            return Ok(());
        }
        self.say_line(unix_ms, uid, |l| {
            format!("{} channel {channel}: {words}", l.name())
        });
        let stream = source.filter(|_| again || other).map(|s| s.stream);
        let sources = self.lines.as_mut().map(|l| &mut l.sources);
        let Some((name, sources)) = stream.zip(sources) else {
            return Ok(());
        };
        if other {
            // Received anew, from the one picked.
            if let Some(s) = sources.remove(&name) {
                self.end_source(now_ms, unix_ms, s.id);
                self.follow_lines(now_ms, unix_ms);
            }
        } else if let Some(id) = sources.get(&name).map(|s| s.id) {
            self.on_lines(now_ms, unix_ms, |r| r.accept(now_ms, id));
        }
        Ok(())
    }

    /// The source a controller names: the stream of this name whose description has this origin and
    /// session, as it is announced now, or as a line knows it. Refused where there is none: the name
    /// alone would take whoever has it. (An empty origin is a stream known to a line already.)
    pub fn line_source(
        &self,
        stream: &str,
        from: u16,
        origin: Option<Ipv4Addr>,
        session: u64,
    ) -> Result<LineSource, Refused> {
        let of = |s: &anyway_stream_proto::sdp::StreamInfo| {
            origin.is_some_and(|o| (s.origin, s.session_id) == (o, session))
        };
        let given = |sdp| LineSource {
            stream: stream.to_string(),
            from,
            sdp,
        };
        let mut announced = self.resolver.announced_as(stream);
        if let Some(s) = announced.find(|s| of(s)) {
            return Ok(given(Some(s.to_sdp())));
        }
        let doc = self.lines.as_ref().and_then(|l| l.doc.as_ref());
        let known = doc.is_some_and(|d| {
            let text = d.known_of(stream).1;
            let sdp = text.and_then(|t| anyway_stream_proto::sdp::Sdp::parse(&t).ok());
            let is = sdp.is_some_and(|s| s.streams().first().is_some_and(of));
            is || (origin.is_none() && d.streams().contains(stream))
        });
        match known {
            true => Ok(given(None)),
            false => Err(LineError::NoSource(stream.to_string()).into()),
        }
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
        let of = self.patch.profile.lines();
        self.edit_lines(now_ms, unix_ms, |doc, own| {
            let comes = !doc.is_carried_by(own) && computers.iter().any(|c| c.id == own);
            if comes && doc.lines.len() > of {
                return Err(LineError::TooManyLines { of });
            }
            doc.set_chain(own, computers)
        })?;
        let name = name.unwrap_or_default();
        self.say(unix_ms, 0, format!("Dante lines are carried by {name}"));
        Ok(())
    }

    /// Another computer's copy of the document, joined with this one's; whose holds now. What it
    /// changes is said, line by line, and lines that it takes away are an alert, with the document
    /// before it kept beside the file.
    pub fn take_lines(&mut self, now_ms: u64, unix_ms: u64, text: &str) -> Result<Holds, Refused> {
        if self.store.store_mode() == Mode::Pinned {
            return Err(Refused::Pinned);
        }
        let most = Most {
            lines: self.patch.profile.lines(),
            bytes: self.patch.profile.document_bytes(),
        };
        let l = self.lines.as_mut().ok_or(LineError::NotHere)?;
        if let Some(why) = &l.not_read {
            return Err(LineError::Newer(why.clone()).into());
        }
        let (doc, holds) = Document::take(l.doc.as_ref(), l.own, text, most)?;
        if l.doc.as_ref() == Some(&doc) {
            return Ok(holds);
        }
        let (mut said, away) = changed_by(l.doc.as_ref(), &doc);
        let kept = match away.is_empty() {
            true => Ok(()),
            false => l.store.keep_before(),
        };
        kept.and_then(|()| l.store.save(&doc))
            .map_err(|e| Refused::NotSaved(e.to_string()))?;
        let from = remote_session(&self.who).unwrap_or_else(|| "another computer".to_string());
        (l.unsaved, l.saved_ms, l.file) = (false, Some(now_ms), None);
        if !away.is_empty() {
            l.taken_away = Some(format!(
                "{}, by a document from {from}. The lines as they were are in {}.before",
                first_few(&away),
                crate::dante::store::DANTE_FILE
            ));
        }
        // A person accepted another unit there: its source is received anew, as that one's.
        let another = l.sources.iter().filter(|(name, s)| {
            let given = doc.known_of(name).0;
            is_another_unit(given.as_deref(), s.unit.as_deref())
        });
        let another: Vec<String> = another.map(|(n, _)| n.clone()).collect();
        let mut doc = doc;
        for name in &another {
            // By its description, where it is announced: two may have the name now.
            let its = doc.known_of(name).0.and_then(|t| Unit::parse(&t));
            let its = its.and_then(|u| u.session);
            let mut all = self.resolver.announced_as(name);
            if let Some(s) = all.find(|s| Some((s.origin, s.session_id)) == its) {
                l.unsaved |= doc.learn_source(name, None, Some(&s.to_sdp()));
            }
        }
        l.doc = Some(doc);
        self.notices.push(Notice::Lines);
        said.splice(0..0, away);
        let more = said.len().saturating_sub(8 * NAMED);
        said.truncate(8 * NAMED);
        said.extend((more > 0).then(|| format!("{more} more changes")));
        for line in said {
            self.say(unix_ms, 0, format!("a document from {from}: {line}"));
        }
        for name in another {
            let sub = self.lines.as_mut().and_then(|l| l.sources.remove(&name));
            if let Some(s) = sub {
                self.end_source(now_ms, unix_ms, s.id);
            }
        }
        self.follow_lines(now_ms, unix_ms);
        Ok(holds)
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
        let send = l.ids.get(&line.uid).filter(|_| l.sent.contains(&line.uid));
        let states = l.channels.get(&line.uid);
        let channels = (1..=line.channels).map(|c| {
            let state = states.and_then(|s| s.get(usize::from(c) - 1)).copied();
            let state = state.unwrap_or(SourceState::Unknown);
            let route = line.route(c);
            let why = route.and_then(|r| match state {
                SourceState::Sent => self.in_doubt(l, &r.stream),
                _ => self.why_silent(l, &r.stream, r.from, state),
            });
            (state, why)
        });
        let who = send.map_or(OnLine::Ours, |id| self.sends.line_who(*id));
        // At once, but for what takes its time to be known.
        let held = l.remarks.get(&(line.uid, 0)).map_or(0, |s| s.held_ms);
        let told = |r: &Remark| {
            let known = r.after_ms <= LINE_SILENT_MS || held >= r.after_ms;
            r.channel == 0 && r.silent && known
        };
        let mut whole = self.remarks(l, line).into_iter();
        LineNow {
            line,
            send: send.and_then(|id| self.sends.state(*id)),
            shared: match who {
                OnLine::Taken(a) => Some((a, false)),
                OnLine::Intruder(a) | OnLine::Beside(a) => Some((a, true)),
                OnLine::Ours | OnLine::Standby(_) => None,
            },
            standby: match who {
                OnLine::Standby(a) => Some(a),
                _ => None,
            },
            why: whole.find(told).map(|r| r.why),
            channels: channels.collect(),
            receiver: l
                .receivers
                .get(&line.uid)
                .map_or(ReceiverState::Unknown, |r| r.state.clone()),
        }
    }

    /// Everything there is to say of a line's sound now: why nothing of it is heard, or why a channel
    /// of it is silent, or who else sends there. Nothing where it is sent whole, by this computer or
    /// by another of the system.
    fn remarks(&self, l: &Lines, line: &Line) -> Vec<Remark> {
        let name = line.name();
        let silent = |why: String, all, after_ms| Remark {
            channel: 0,
            kind: AlertKind::LineSilent,
            all,
            silent: true,
            after_ms,
            why,
        };
        let shared = |why: String, silent, after_ms| Remark {
            channel: 0,
            kind: AlertKind::LineAddressShared,
            all: false,
            silent,
            after_ms,
            why,
        };
        let Some(doc) = l.doc.as_ref() else {
            return Vec::new();
        };
        if let Some(why) = l.why_not() {
            // Another computer's, which announces what it sends about every 30 s.
            let others = doc.chain.rules == RULES;
            let own = self.own_address;
            let mut senders = self.resolver.senders_at(line.group, line.session_id);
            if others && senders.any(|a| Some(a) != own) {
                return Vec::new();
            }
            let mine = doc
                .chain
                .computers
                .iter()
                .any(|c| c.name == self.patch.name);
            let why = match (others, mine) {
                (false, _) => why,
                (true, true) => format!("{why}, by that computer's ID, which is not this one's (it was set up again, or the folder is a copy): choose this computer to carry them"),
                (true, false) => format!("{why}, and it is not heard on the network"),
            };
            let after_ms = match others {
                true => LOOK_FIRST_MS + LINE_SILENT_MS,
                false => LINE_SILENT_MS,
            };
            return vec![silent(why, true, after_ms)];
        }
        if let Some(why) = self.why_left_out(l, doc, line) {
            return vec![silent(why, true, LINE_SILENT_MS)];
        }
        let Some(id) = l.ids.get(&line.uid).copied() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        match self.sends.line_who(id) {
            OnLine::Taken(a) => {
                let why = format!("{a} already sends to {name}'s address, so {name} is not sent");
                return vec![shared(why, true, 0)];
            }
            OnLine::Standby(_) if doc.chain.computers.len() > 1 => return Vec::new(),
            OnLine::Standby(a) => {
                let why = format!("{a} sends {name}, though only this computer is to: its folder or its disk is a copy of this one's. {name} is not sent beside it");
                return vec![shared(why, false, LINE_SILENT_MS)];
            }
            OnLine::Intruder(a) => {
                let why = format!("{a} sends to {name}'s address too. {name} goes on, and what its receiver plays is not known: switch the other one off");
                out.push(shared(why, false, 0));
            }
            OnLine::Beside(a) => {
                let why = format!(
                    "{a} and this computer both send {name}, and neither gives way: switch one off"
                );
                out.push(shared(why, false, LINE_BESIDE_MS));
            }
            OnLine::Ours => {}
        }
        match self.sends.line_why_not(id) {
            Some(LineWhy::AllOfThem(why)) => return vec![silent(why, true, LINE_SILENT_MS)],
            Some(LineWhy::It(why)) => {
                out.push(silent(why, false, LINE_SILENT_MS));
                return out;
            }
            None => {}
        }
        let states = l.channels.get(&line.uid).into_iter().flatten();
        for (channel, state) in (1u16..).zip(states) {
            let Some(r) = line.route(channel) else {
                continue;
            };
            let Some(why) = self.why_silent(l, &r.stream, r.from, *state) else {
                continue;
            };
            out.push(Remark {
                channel,
                kind: match state {
                    SourceState::OtherClock | SourceState::NoClock => AlertKind::LineOtherClock,
                    _ => AlertKind::LineSilent,
                },
                ..silent(why, false, LINE_SILENT_MS)
            });
        }
        out
    }

    /// Why this engine, which carries the lines, does not send this one.
    fn why_left_out(&self, l: &Lines, doc: &Document, line: &Line) -> Option<String> {
        let at = |s: &&SendStream| s.enabled && (s.group, s.port) == (line.group, line.port);
        if doc.shares_address(line) {
            return Some(format!("another line has its address, {}", line.group));
        }
        if let Some(s) = self.patch.sends.iter().find(at) {
            return Some(format!("the send \"{}\" has its address", s.name));
        }
        let most = self.patch.profile.lines();
        (l.sent.len() >= most && !l.sent.contains(&line.uid))
            .then(|| format!("this computer sends {most} Dante lines, the most: remove some"))
    }

    /// Why a line's channel whose source is `stream` is silent.
    fn why_silent(&self, l: &Lines, stream: &str, from: u16, s: SourceState) -> Option<String> {
        let sub = l.sources.get(stream);
        let state = sub.and_then(|s| self.resolver_of(s.id).state(s.id));
        Some(match s {
            SourceState::Unknown | SourceState::None | SourceState::Sent => return None,
            SourceState::NoChannel => format!("{stream} has no channel {from} now"),
            SourceState::OtherClock => self.other_clock(sub, stream),
            SourceState::NoClock => {
                let why = sub.and_then(|s| l.clocks.get(&s.id)).and_then(|c| c.why);
                let its = sub.and_then(|s| self.resolver_of(s.id).described_by_sender(s.id));
                let names = its.is_some_and(crate::resolve::names_ptp);
                match why.filter(|_| names) {
                    Some(StreamClockWhy::NoLock) => format!("{stream}: this computer had no PTP lock when it began to receive it, and begins again"),
                    Some(StreamClockWhy::NoisyLock) => format!("{stream}: this computer's PTP lock was too unsteady when it began to receive it, and it begins again"),
                    Some(StreamClockWhy::Other) => format!("{stream} is not timed by PTP: it names a PTP clock and does not keep to it"),
                    None => format!("{stream} is not timed by PTP"),
                }
            }
            SourceState::Loop => format!("{stream} is a Dante line itself"),
            SourceState::Silent => match state {
                None => format!(
                    "{stream} is not received: the lines carry {} different sources already, the most",
                    self.patch.profile.line_sources()
                ),
                Some(st) => not_played(stream, st).unwrap_or_else(|| match st.fine {
                    Fine::Conflict => format!("two sources are named {stream}"),
                    Fine::FormatMismatch => format!("{stream}: format mismatch"),
                    Fine::Held => format!("{stream}: this computer has no room for its audio"),
                    _ => format!("{stream}: no packets"),
                }),
            },
        })
    }

    /// Whose clock a source names, and whose this engine follows.
    fn other_clock(&self, sub: Option<&SourceSub>, stream: &str) -> String {
        use anyway_stream_proto::sdp::RefClock;
        let ours = self.line_clock();
        let who = |id: Option<[u8; 8]>| id.map_or("no leader".into(), |id| identity_text(&id));
        let its = sub.and_then(|s| self.resolver_of(s.id).described_by_sender(s.id));
        match its.map(|s| &s.ref_clock) {
            Some(RefClock::Ptp {
                grandmaster,
                domain,
            }) => format!(
                "Different clocks: {stream} names the PTP leader {} in domain {domain}, this computer follows {} in domain {}",
                identity_text(&grandmaster.0),
                who(ours.leader),
                ours.domain
            ),
            _ => format!("Different clocks: {stream}, {}", self.patch.name),
        }
    }

    /// What is in doubt of a source that is sent on: it may be another device.
    fn in_doubt(&self, l: &Lines, stream: &str) -> Option<String> {
        let id = l.sources.get(stream)?.id;
        let st = self.resolver_of(id).state(id)?;
        let shared = || {
            let other = st.shared.as_ref()?;
            Some(format!(
                "{other} is announced at the address {stream} comes from"
            ))
        };
        let elsewhere = || {
            let (from, at) = st.elsewhere?;
            Some(format!("{stream} comes from {from} as a new session: another device may have that address now. {}{at}", crate::health::FOUND_AT))
        };
        st.replaced
            .as_ref()
            .map(|w| format!("{stream}: {w}"))
            .or_else(elsewhere)
            .or_else(shared)
    }

    /// Who was heard sending to a line's address in one window of listening
    /// ([`SendAction::Listen`]). The engine's own packets may be among them: they are told by the
    /// address the engine was given ([`Core::set_own_address`]), which has to be the one the lines
    /// leave from. From another, they read as a second computer's.
    pub fn line_heard(&mut self, now_ms: u64, unix_ms: u64, id: u32, heard: &[Heard]) {
        let ours: Vec<Ipv4Addr> = self.own_address.into_iter().collect();
        let acts = self.sends.line_heard(now_ms, id, &ours, heard);
        self.apply_sends(unix_ms, acts);
    }

    /// Whether the description of what subscription `id` receives is to be asked for again, where it
    /// can be: it is a line's source, and its clock is not this engine's. A listing (RAVENNA) is read
    /// once, when it appears, so after a change of leader it names the old one for good.
    pub fn line_source_to_ask(&mut self, now_ms: u64, id: u32) -> bool {
        let Some(c) = self.lines.as_mut().and_then(|l| l.clocks.get_mut(&id)) else {
            return false;
        };
        let due = c.asked_ms.is_none_or(|t| now_ms >= t + ASK_AGAIN_MS);
        if c.doubted && due {
            c.asked_ms = Some(now_ms);
        }
        c.doubted && due
    }

    /// A report on a source's session, for its clock.
    pub(super) fn line_source_report(&mut self, id: u32, report: &Report) {
        if let Some(c) = self.lines.as_mut().and_then(|l| l.clocks.get_mut(&id)) {
            (c.ptp, c.why) = (report.ptp, report.stream_clock_why);
        }
    }

    /// The groups of the lines, sent or not: nothing else is to be sent there.
    pub(super) fn line_groups(&self) -> BTreeSet<Ipv4Addr> {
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
    /// been asked already. Once a pass ([`Core::tick`]), and at once after a person's change.
    pub(super) fn follow_lines(&mut self, now_ms: u64, unix_ms: u64) {
        // Away while it runs.
        let Some(mut l) = self.lines.take() else {
            return;
        };
        if l.not_read.is_some() && now_ms >= l.read_again_ms {
            l.read_again_ms = now_ms + READ_AGAIN_MS;
            l.load();
            let own = l.own;
            l.doc.iter_mut().for_each(|d| d.own_id = Some(own));
            self.notices.push(Notice::Lines);
        }
        self.learn_sources(&mut l, unix_ms);
        let sent: Vec<Line> = self.lines_sent(&mut l);
        self.follow_sends(&mut l, &sent, now_ms, unix_ms);
        self.follow_sources(&mut l, &sent, now_ms, unix_ms);
        self.learn_sources(&mut l, unix_ms);
        self.follow_routes(&mut l, &sent, now_ms);
        self.follow_receivers(&mut l, now_ms, unix_ms);
        self.follow_remarks(&mut l, now_ms);
        self.line_alerts(&mut l, unix_ms);
        self.save_learned(&mut l, now_ms, unix_ms);
        self.lines = Some(l);
    }

    /// The lines this engine sends, where it carries them: as many as it takes, those it sends
    /// already first, so that none that comes takes the place of one that is there; else in the
    /// document's order.
    fn lines_sent(&self, l: &mut Lines) -> Vec<Line> {
        let was = std::mem::take(&mut l.sent);
        let Some(doc) = l.doc.as_ref().filter(|_| l.why_not().is_none()) else {
            return Vec::new();
        };
        // With none sent, none is left out for the number of them.
        let free = |line: &&Line| self.why_left_out(l, doc, line).is_none();
        let mut sent: Vec<Line> = doc.lines.iter().filter(free).cloned().collect();
        sent.sort_by_key(|line| !was.contains(&line.uid));
        sent.truncate(self.patch.profile.lines());
        l.sent = sent.iter().map(|line| line.uid).collect();
        sent
    }

    /// An ID for a line or a source: from the top down, where the patch's, which count up from 1,
    /// never come but by hand.
    fn line_id(&self, l: &mut Lines) -> u32 {
        loop {
            let id = l.last_id;
            l.last_id -= 1;
            if self.patch.get(id).is_none() && self.patch.send(id).is_none() {
                return id;
            }
        }
    }

    fn follow_sends(&mut self, l: &mut Lines, sent: &[Line], now_ms: u64, unix_ms: u64) {
        let all: BTreeSet<Id> = l
            .doc
            .iter()
            .flat_map(|d| d.lines.iter().map(|l| l.uid))
            .collect();
        for uid in &all {
            if !l.ids.contains_key(uid) {
                let id = self.line_id(l);
                l.ids.insert(*uid, id);
            }
        }
        let delay = l.doc.as_ref().map_or(0, |d| d.chain.delay_ms);
        for line in sent {
            let id = l.ids[&line.uid];
            self.line_names.insert(id, line.name());
            let acts = self.sends.upsert_line(now_ms, id, line, delay);
            self.apply_sends(unix_ms, acts);
        }
        let ids = l
            .ids
            .iter()
            .filter(|(uid, id)| !l.sent.contains(uid) && self.line_names.contains_key(id));
        let over: Vec<(Id, u32)> = ids.map(|(uid, id)| (*uid, *id)).collect();
        for (uid, id) in over {
            let acts = self.sends.end_line(id, !all.contains(&uid));
            self.apply_sends(unix_ms, acts);
            self.line_names.remove(&id);
            l.told.remove(&id);
        }
        l.ids.retain(|uid, _| all.contains(uid));
        l.receivers.retain(|uid, _| all.contains(uid));
    }

    /// One subscription for each stream that a channel of a line sent carries.
    fn follow_sources(&mut self, l: &mut Lines, sent: &[Line], now_ms: u64, unix_ms: u64) {
        let most = self.patch.profile.line_sources();
        let mut wanted: BTreeSet<&str> = BTreeSet::new();
        for r in sent.iter().flat_map(|line| &line.routes) {
            // A document that was given may ask for more than an edit could.
            if wanted.len() < most && !is_line_name(&r.stream) {
                wanted.insert(&r.stream);
            }
        }
        let over: Vec<String> = l
            .sources
            .keys()
            .filter(|n| !wanted.contains(n.as_str()))
            .cloned()
            .collect();
        for name in over {
            if let Some(s) = l.sources.remove(&name) {
                l.clocks.remove(&s.id);
                self.end_source(now_ms, unix_ms, s.id);
            }
        }
        let new: Vec<&str> = wanted
            .into_iter()
            .filter(|n| !l.sources.contains_key(*n))
            .collect();
        for name in new {
            let id = self.line_id(l);
            let doc = l.doc.as_ref();
            let (unit, sdp) = doc.map(|d| d.known_of(name)).unwrap_or_default();
            let sub = Subscription {
                id,
                label: String::new(),
                name: name.to_string(),
                identity: unit.clone(),
                enabled: true,
                follow: Some(Follow::Name),
                last_ptp: true,
                redundant_set: 0,
                map: Vec::new(),
                paths: vec![PathEntry { endpoint: id, sdp }],
            };
            l.sources.insert(name.to_string(), SourceSub { id, unit });
            l.clocks.insert(id, SourceClock::default());
            self.line_sources.insert(id);
            if self.line_resolver.is_none() {
                self.line_resolver = Some(Box::new(self.resolver.for_lines()));
            }
            self.on_lines(now_ms, unix_ms, |r| r.upsert(now_ms, &sub));
        }
    }

    /// A line's source is received no more.
    fn end_source(&mut self, now_ms: u64, unix_ms: u64, id: u32) {
        self.on_lines(now_ms, unix_ms, |r| r.remove(now_ms, id));
        self.line_sources.remove(&id);
        if self.line_sources.is_empty() {
            self.line_resolver = None;
        }
        self.audio.remove(&id);
        if let Some(l) = &mut self.lines {
            l.clocks.remove(&id);
        }
    }

    /// Writes what the resolver learned of the sources into their routes.
    fn learn_sources(&mut self, l: &mut Lines, unix_ms: u64) {
        for act in std::mem::take(&mut self.source_acts) {
            match act {
                Action::Remember {
                    id, sdp, identity, ..
                } => {
                    let Some(name) = l.name_of(id).cloned() else {
                        continue;
                    };
                    if let Some(doc) = l.doc.as_mut() {
                        l.unsaved |= doc.learn_source(&name, identity.as_deref(), Some(&sdp));
                    }
                    if let Some((s, unit)) = l.sources.get_mut(&name).zip(identity) {
                        s.unit = Some(unit).filter(|u| !u.is_empty());
                    }
                }
                Action::Say { id, line } => {
                    if let Some(n) = l.name_of(id) {
                        let line = format!("for the Dante lines, {n}: {line}");
                        self.say(unix_ms, 0, line);
                    }
                }
                Action::Changed { .. } => self.notices.push(Notice::Lines),
                _ => {}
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
        for id in l.sources.values().map(|s| s.id) {
            let c = l.clocks.entry(id).or_default();
            let received = self.resolver_of(id).state(id).map(|s| s.fine) == Some(Fine::Receiving);
            let its = self.resolver_of(id).described_by_sender(id);
            c.doubted = its.is_some_and(|s| names_another_leader(&s.ref_clock, clock));
            match its {
                None => {
                    *c = SourceClock {
                        asked_ms: c.asked_ms,
                        ..SourceClock::default()
                    }
                }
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
                    if is_line_name(&r.stream) {
                        return (SourceState::Loop, None);
                    }
                    let id = l.sources.get(&r.stream).map(|s| s.id);
                    let state = id.and_then(|id| self.resolver_of(id).state(id));
                    let c = id.and_then(|id| l.clocks.get(&id)).cloned();
                    let c = c.unwrap_or_default();
                    let listens = id.is_none_or(|id| self.resolver_of(id).is_listening(id));
                    let stream = id
                        .and_then(|id| self.resolver_of(id).joined(id))
                        .map(|(s, _)| s);
                    let its = id.and_then(|id| self.resolver_of(id).described_by_sender(id));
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
                states.push(state);
                carries.push(carried);
            }
            let id = l.ids[&line.uid];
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

    /// Goes through the remarks of every line, and counts for how long each holds.
    fn follow_remarks(&mut self, l: &mut Lines, now_ms: u64) {
        let ms = l.passed_ms.map_or(0, |t| now_ms.saturating_sub(t));
        l.passed_ms = Some(now_ms);
        let lines = l.doc.as_ref().map_or(&[][..], |d| &d.lines);
        let mut now: BTreeMap<(Id, u16), Remark> = BTreeMap::new();
        for line in lines {
            for r in self.remarks(l, line) {
                now.insert((line.uid, r.channel), r);
            }
        }
        let route = |uid: Id, channel: u16| {
            let line = lines.iter().find(|l| l.uid == uid)?;
            line.route(channel).map(|r| (r.stream.clone(), r.from))
        };
        let words = |all: &BTreeMap<(Id, u16), Standing>| -> Vec<((Id, u16), String)> {
            let told = all.iter().filter(|(_, s)| s.over_ms == 0);
            told.map(|(key, s)| (*key, s.last.why.clone())).collect()
        };
        let before = words(&l.remarks);
        let mut was = std::mem::take(&mut l.remarks);
        // Another source has its own time to come.
        was.retain(|(uid, c), s| lines.iter().any(|l| l.uid == *uid) && route(*uid, *c) == s.of);
        for (key, last) in now {
            let before = was.remove(&key);
            let held_ms = before.map_or(0, |s| s.held_ms + ms);
            let of = route(key.0, key.1);
            let standing = Standing {
                of,
                held_ms,
                over_ms: 0,
                last,
            };
            l.remarks.insert(key, standing);
        }
        for (key, mut s) in was {
            s.over_ms += ms;
            if s.over_ms < LINE_SOUNDS_MS.min(s.last.after_ms) {
                l.remarks.insert(key, s);
            }
        }
        if words(&l.remarks) != before {
            self.notices.push(Notice::Lines);
        }
    }

    /// Raises and clears the alerts of the lines, as they are now.
    fn line_alerts(&mut self, l: &mut Lines, unix_ms: u64) {
        let mut now: BTreeMap<(AlertKind, u32), Vec<String>> = BTreeMap::new();
        let mut all: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        let mut channels: BTreeMap<(AlertKind, u32), (String, Vec<String>)> = BTreeMap::new();
        let doc = l.doc.as_ref();
        let line = |uid: &Id| doc.and_then(|d| d.line(*uid));
        let due = l
            .remarks
            .iter()
            .filter(|(_, s)| s.held_ms >= s.last.after_ms);
        for ((uid, channel), s) in due {
            let (Some(line), Some(id)) = (line(uid), l.ids.get(uid)) else {
                continue;
            };
            let (key, why) = ((s.last.kind, *id), &s.last.why);
            match (s.last.all, *channel) {
                (true, _) => all.entry(why.as_str()).or_default().push(named(line)),
                (_, 0) if s.last.kind == AlertKind::LineAddressShared => {
                    now.entry(key).or_default().push(why.clone())
                }
                (_, 0) => {
                    let text = format!("{} is not sent: {why}", named(line));
                    now.entry(key).or_default().push(text)
                }
                (_, c) => {
                    let of = channels
                        .entry(key)
                        .or_insert_with(|| (line.name(), Vec::new()));
                    of.1.push(format!("channel {c}: {why}"));
                }
            }
        }
        for (key, (name, of)) in channels {
            let text = format!("{name}, {}", of.join("; "));
            now.entry(key).or_default().push(text);
        }
        // What holds for all of them is one alert, not sixteen.
        let not_sent = all
            .into_iter()
            .map(|(why, names)| format!("{} not sent: {why}", first_few(&names)));
        let of_all: Vec<(AlertKind, String)> = not_sent
            .map(|t| (AlertKind::LineSilent, t))
            .chain(self.lines_remarks(l))
            .collect();
        for (kind, text) in of_all {
            now.entry((kind, 0)).or_default().push(text);
        }
        let now: BTreeMap<(AlertKind, u32), String> = now
            .into_iter()
            .map(|(key, all)| {
                let more = all.len().saturating_sub(NAMED);
                let mut text = all.into_iter().take(NAMED).collect::<Vec<_>>().join("; ");
                if more > 0 {
                    text.push_str(&format!("; and {more} more"));
                }
                (key, text)
            })
            .collect();
        let was = std::mem::take(&mut l.alerts);
        for key in was.keys().filter(|k| !now.contains_key(k)) {
            let (changes, moved) = self
                .health
                .hold_at(key.0, key.1, false, unix_ms, String::new());
            self.take_held(unix_ms, changes, moved);
        }
        for (key, text) in now.iter().filter(|(k, t)| was.get(k) != Some(t)) {
            let (changes, moved) = self
                .health
                .hold_at(key.0, key.1, true, unix_ms, text.clone());
            self.take_held(unix_ms, changes, moved);
        }
        l.alerts = now;
    }

    /// What there is to say of the lines beside their sound: their receivers, their names, their
    /// sources' units, their file and the versions of them.
    fn lines_remarks(&self, l: &Lines) -> Vec<(AlertKind, String)> {
        let mut out = Vec::new();
        let file = l.file.iter().map(|t| (AlertKind::LinesFile, t.clone()));
        out.extend(file);
        let away = l.taken_away.iter();
        out.extend(away.map(|t| (AlertKind::LinesTakenAway, t.clone())));
        let Some(doc) = l.doc.as_ref() else {
            return out;
        };
        let groups: BTreeSet<Ipv4Addr> = doc.lines.iter().map(|l| l.group).collect();
        for line in &doc.lines {
            let name = line.name();
            let receiver = l.receivers.get(&line.uid).map(|r| &r.state);
            let other = receiver.filter(|s| matches!(s, ReceiverState::OtherUnit { .. }));
            if let Some(words) = other.and_then(|s| s.words(&line.receiver.name)) {
                out.push((AlertKind::LineReceiver, format!("{name}: {words}")));
            }
            let mut others = self.resolver.announced_as(&name);
            if let Some(s) = others.find(|s| !groups.contains(&s.destination)) {
                let text = format!("Another system has an {name} too, at {}", s.destination);
                out.push((AlertKind::LineNameTaken, text));
            }
            let twin = doc.lines.iter().find(|t| t.number == line.number);
            if let Some(t) = twin.filter(|t| t.uid != line.uid) {
                let text = format!(
                    "two lines of this system are {name}: {} is for {}, {} for {}",
                    t.group, t.receiver.name, line.group, line.receiver.name
                );
                out.push((AlertKind::LineNameTaken, text));
            }
            for kept in doc.kept_lines.iter().filter(|k| k.uid == line.uid) {
                let of = |v: &Line| {
                    let all: Vec<String> = (1..=v.channels).map(|c| carries(v, c)).collect();
                    all.join(", ")
                };
                let text = format!(
                    "{name} was changed on two computers while they were apart. It carries {}; {} was to have carried {}. Route it as it should be",
                    of(line),
                    name_of(doc, kept.by),
                    of(kept)
                );
                out.push((AlertKind::LineVersions, text));
            }
        }
        if let Some(kept) = doc.kept_chains.first() {
            let text = format!(
                "who carries the Dante lines, or their delay, was changed on two computers while they were apart. It is {} and {} ms; {} chose {} and {} ms. Choose again",
                carrier(doc),
                doc.chain.delay_ms,
                name_of(doc, kept.by),
                kept.computers.first().map_or("", |c| c.name.as_str()),
                kept.delay_ms
            );
            out.push((AlertKind::LineVersions, text));
        }
        for name in l.sources.keys() {
            if let Some(why) = self.in_doubt(l, name) {
                let of = |line: &&Line| line.routes.iter().any(|r| r.stream == *name);
                let on: Vec<String> = doc.lines.iter().filter(of).map(Line::name).collect();
                let text = format!("on {}, {why}", first_few(&on));
                out.push((AlertKind::LineSource, text));
            }
        }
        out
    }

    /// Saves what was learned, at most once every [`REMEMBER_SAVE_MS`].
    fn save_learned(&mut self, l: &mut Lines, now_ms: u64, unix_ms: u64) {
        let due = l.saved_ms.is_none_or(|t| now_ms >= t + REMEMBER_SAVE_MS);
        let Some(doc) = l
            .doc
            .as_ref()
            .filter(|_| l.unsaved && due && l.not_read.is_none())
        else {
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
            self.learn_sources(&mut l, unix_ms);
            l.saved_ms = None;
            self.save_learned(&mut l, 0, unix_ms);
            self.lines = Some(l);
        }
    }
}

/// A computer of the chain by its name, another by its ID.
fn name_of(doc: &Document, id: Id) -> String {
    let its = doc.chain.computers.iter().find(|c| c.id == id);
    let its = its.map(|c| c.name.clone()).filter(|n| !n.is_empty());
    its.unwrap_or_else(|| format!("the computer {id}"))
}
