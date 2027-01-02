// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The core's Dante output blocks ([`crate::dante`]): the document they are kept in, a send for
//! each, a subscription for each source, and what each channel carries from now on. Nothing of it
//! runs until the program says so ([`Core::carry_lines`]).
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
//! The price: a stream used by both is received twice, 1 MB more for a stereo one, out of a share that
//! is the lines' own ([`crate::profile::Profile::line_audio_bytes`]); and of two devices with one name each may play another, as two
//! subscriptions may.
//!
//! **Silent is said.** [`Core::remarks`] is the one place that knows, for every line of the document,
//! sent or not, why its receiver hears nothing. The alerts come from there, and what a controller
//! reads.

use super::*;
use crate::dante::document::{
    is_another_unit, is_block, keywords_of, name_key, session_of, Avoid, Computer, Document, Holds,
    Id, Line, LineError, Most, Route, Session, Source as LineSource, DANTE_AES67_LATENCY_MS,
    MAX_BEFORE, RULES,
};
use crate::dante::line::{
    names_another_leader, names_our_leader, source_state, LineClock, Received, SourceState,
    LOOK_FIRST_MS,
};
use crate::dante::store::{DanteStore, Loaded as LinesLoaded};
use crate::line::{Line as Words, Marked};
use crate::patch::PathEntry;
use crate::resolve::{LineHeard, OnLine, StreamClockWhy};
use crate::send_state::{
    Backs, Carried, Goes, LineWhy, Listening, SendClock, LINE_WATCH_MS, NOT_CARRIED_MS, OPENING,
};
use crate::unit::{By, Last, Unit};

mod peers;
mod place;

/// How long a line, or a routed channel, is silent before that is an alert: a source that has just
/// been routed, or whose session starts again, has its time to come.
const LINE_SILENT_MS: u64 = 7_000;
/// How long it sounds again before that is over. What comes and goes is silent in sum.
const LINE_SOUNDS_MS: u64 = 5_000;
/// How long two computers send one line side by side before that is an alert: one gives way.
const LINE_BESIDE_MS: u64 = 15_000;
/// A computer that does not carry the lines says that nobody is heard sending one after this many
/// windows in a row without it: 10 to 15 s after the last packet.
const WATCHED_EMPTY: u32 = 3;
/// How often a file that could not be read is tried again.
const READ_AGAIN_MS: u64 = 30_000;
/// How often a listing whose clock is in doubt is asked again.
const ASK_AGAIN_MS: u64 = 30_000;
/// How often it is said in the history that an alert says something else by now, at most.
const TELL_AGAIN_MS: u64 = 10_000;
/// The lines an alert names, and the changes it tells, at most.
const NAMED: usize = 6;
/// The button of a block's own view by which a person says that the device found for its channel is the
/// right one (the source it has, given again).
pub const RIGHT_ONE: &str = "It is the right one";
/// How this engine comes to send blocks that another is to: the page's list of the engines that send.
pub const ADD_HERE: &str = "add this engine under Engines, in Dante out on the page";

/// The subscription a source is received by.
struct SourceSub {
    id: u32,
    /// The unit it goes by, as it was given or has said last.
    unit: Option<String>,
    /// It was known by a description when the subscription was made.
    described: bool,
    /// And is received by it: a gateway announces it.
    by_sdp: bool,
}

/// What a computer that does not carry the lines hears of one.
struct Watch {
    /// The line's ID with the runner.
    id: u32,
    ssrc: u32,
    /// The last window, and how many without the line since it was heard.
    window_ms: Option<u64>,
    empty: u32,
    /// Who sent it last.
    from: Option<Ipv4Addr>,
    /// It has been heard since this began.
    heard: bool,
}

/// What a source is received by, and its clock as its session says.
#[derive(Clone, Debug, Default)]
struct SourceClock {
    /// Why its session cannot run.
    failed: Option<Words>,
    ptp: Option<bool>,
    why: Option<StreamClockWhy>,
    /// Its packets come.
    comes: bool,
    /// Its description may be an old one, and when it was last asked for again.
    doubted: bool,
    asked_ms: Option<u64>,
    /// The session (origin and ID) that has named the line's leader. Another unit of the name that
    /// takes over is not on its way to a new leader with it.
    named_ours: Option<(Ipv4Addr, u64)>,
    /// Since when it has named another.
    other_since_ms: Option<u64>,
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
    why: Words,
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
    not_read: Option<Words>,
    read_again_ms: u64,
    since_ms: u64,
    /// The ID of each line of the document: its send's, and its alerts'.
    ids: BTreeMap<Id, u32>,
    /// Since when no engine is heard sending a block; and whether this engine could send at any time
    /// since its start.
    unsent: BTreeMap<Id, u64>,
    could: bool,
    /// Who sends what, as a page was last told, and when that was looked at ([`Core::tell_who_sends`]).
    who: WhoSends,
    who_ms: u64,
    /// The lines that are sent.
    sent: BTreeSet<Id>,
    /// By the stream's name.
    sources: BTreeMap<String, SourceSub>,
    clocks: BTreeMap<u32, SourceClock>,
    /// The PTP leader last known, and when it took the place of another.
    leader: Option<[u8; 8]>,
    leader_since_ms: Option<u64>,
    last_id: u32,
    /// What each line's channels do.
    channels: BTreeMap<Id, Vec<SourceState>>,
    remarks: BTreeMap<(Id, u16), Standing>,
    /// The lines that another computer is to send.
    watched: BTreeMap<Id, Watch>,
    /// When the remarks were last gone through.
    passed_ms: Option<u64>,
    /// The alerts that stand.
    alerts: BTreeMap<(AlertKind, u32), Words>,
    /// What there is to say of the file, until a person changes something here.
    file: Option<Words>,
    /// What other computers' documents took away, one text for each, until a person changes something
    /// here.
    taken_away: Vec<Words>,
    /// What was changed here and is lost by a document that came, until a person changes something.
    overtaken: Vec<Words>,
    /// The refusal said last, and when.
    refused: Option<(Words, u64)>,
    /// Learned and not saved yet; when the file was last written.
    unsaved: bool,
    saved_ms: Option<u64>,
    /// Why it could not be, the last time.
    save_failing: Option<Words>,
    /// What the history has of each alert that stands, and since when.
    told: BTreeMap<(AlertKind, u32), (Words, u64)>,
    /// The other engines of the chain found by DNS-SD, as this one reads them ([`peers`]).
    peers: BTreeMap<Id, crate::dante::peers::Peer>,
    /// A peer's document was joined, or read to be this one's, since the start.
    peer_joined: bool,
    /// Who is to send each block, as of the last pass ([`place`]); the engines heard then; the
    /// engine that was last to send each block.
    placement: crate::dante::place::Placement,
    heard: BTreeSet<Id>,
    last_seat: BTreeMap<Id, Id>,
    /// The blocks that a person had moved, on their way ([`place::Move`]); the count of Rebalance
    /// followed last (None before the engine is settled); and since when there is a later one that
    /// this engine has not followed.
    moving: BTreeMap<Id, place::Move>,
    rebalanced: Option<u64>,
    behind_ms: Option<u64>,
}

/// The lines as a controller reads them.
#[derive(Clone, Debug, PartialEq)]
pub struct LinesNow<'a> {
    /// None before the first line.
    pub document: Option<&'a Document>,
    /// Why this engine sends none of them.
    pub why_not: Option<Words>,
    pub lines: Vec<LineNow<'a>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LineNow<'a> {
    pub line: &'a Line,
    /// The endpoint that its alerts have in [`Health`], which is not what a controller is told
    /// ([`crate::health::Alert::about`]).
    pub alerts_at: Option<u32>,
    /// Its send's state; None where this engine does not send it.
    pub send: Option<&'a SendState>,
    /// Who else sends to its address, and whether it is sent all the same.
    pub shared: Option<(Ipv4Addr, bool)>,
    /// The other computer of the system that sends it, while this one stands by.
    pub standby: Option<Ipv4Addr>,
    /// Why its receiver hears nothing of it, silence included; None where it is sent, by this
    /// computer or another. What may be said of one channel alone stands there.
    pub why: Option<Words>,
    /// Each channel's state, and why it is silent, or what is in doubt of what it carries.
    pub channels: Vec<(SourceState, Option<Words>)>,
    /// Which of them have a source that is another device than the one chosen, or may be: the source given
    /// again accepts it.
    pub acceptable: Vec<bool>,
    /// The block's name, which is its session's; a label for each of its channels ("" for none);
    /// its delay; and the engine that sends it while that is heard.
    pub name: &'a str,
    pub labels: &'a [String],
    pub delay_ms: u16,
    pub home: Id,
    /// Another system announces a block of a name like this one's, or this one has two of it.
    pub name_taken: bool,
    /// Another version of it waits, chosen on a computer that was apart.
    pub two_versions: bool,
}

/// The engines of the chain and what each does, who sends each block, and how each send here fares.
#[derive(Default, PartialEq, Eq)]
struct WhoSends {
    chain: Vec<(Computer, Carrier)>,
    senders: BTreeMap<Id, BTreeSet<Id>>,
    sends: Vec<(Id, bool, Option<crate::send_state::SendFine>)>,
}

/// What is known of a computer that carries the lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Carrier {
    /// It is found on the network, and that is all.
    Unknown,
    Sends,
    /// It would send them, and there is none or another one does.
    Ready,
    NotHere,
}

impl From<LineError> for Refused {
    fn from(e: LineError) -> Refused {
        Refused::Line(e)
    }
}

impl Lines {
    /// Why this engine sends no line; None where it does.
    fn why_not(&self) -> Option<Words> {
        let Some(doc) = self.doc.as_ref() else {
            return self.not_read.clone();
        };
        if doc.chain.rules != RULES {
            return Some(entry!(
                Error,
                Stream,
                "the Dante output blocks are made by rules {}, which this version does not know: it sends none",
                doc.chain.rules
            ));
        }
        // One without lines is nobody's.
        if doc.is_carried_by(self.own) || doc.lines.is_empty() {
            return None;
        }
        Some(entry!(
            Info,
            Stream,
            "{} sends to the Dante devices",
            line::name(carrier(doc))
        ))
    }

    /// What is in the file, or in the copy before it; and what is to be said of that.
    fn load(&mut self) {
        (self.not_read, self.file) = (None, None);
        self.doc = match self.store.load() {
            LinesLoaded::Absent => None,
            LinesLoaded::Document(d) => Some(*d),
            LinesLoaded::Recovered(d, why) => {
                self.file = Some(entry!(
                    Error,
                    File,
                    "{}; the copy before it is used, so the last change may be lost",
                    why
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
                    Some(_) => "the copy before it is used, and no block can be changed",
                    None => "no Dante output block is sent, and none can be changed",
                };
                let why = entry!(Error, File, "{}: {}", why, then);
                (self.not_read, self.file) = (Some(why.clone()), Some(why));
                copy.map(|d| *d)
            }
        };
    }

    /// At a start: what a document took away before it, and nobody has looked at since.
    fn look_before(&mut self) {
        let Some((before, doc)) = self.store.load_before().zip(self.doc.as_ref()) else {
            return;
        };
        let away = before.lines.iter().filter(|b| doc.line(b.uid).is_none());
        let away: Vec<Words> = away.map(named).collect();
        if away.is_empty() {
            return self.store.before_seen();
        }
        let away = first_few(&away);
        let text = entry!(
            Info,
            File,
            "{} removed, by another computer's document",
            away
        );
        self.taken_away.push(text);
    }

    fn name_of(&self, id: u32) -> Option<&String> {
        let mut all = self.sources.iter();
        all.find(|(_, s)| s.id == id).map(|(n, _)| n)
    }
}

/// What a start needs to know a source by that is received by its description, `sdp`: where it sends from,
/// its session, and that it was played there. The resolver learns none of it of such a one. None where
/// `had` says it.
fn unit_described(had: Option<&str>, sdp: &str) -> Option<String> {
    let its = anyway_stream_proto::sdp::Sdp::parse(sdp).ok()?.streams();
    let its = its.into_iter().next()?;
    let session = Some((its.origin, its.session_id));
    let had = had.and_then(Unit::parse).filter(|u| u.session == session);
    if had
        .as_ref()
        .is_some_and(|u| u.from.is_some() && u.last.is_some())
    {
        return None;
    }
    let from = its.source.unwrap_or(its.origin);
    let unit = Unit {
        from: Some(from),
        session,
        last: Some(Last {
            at: (its.destination, its.port),
            from: (from, None),
            paired: false,
        }),
        by: Some(By::Person),
        ..had.unwrap_or_default()
    };
    Some(unit.to_text())
}

/// The computer that carries the lines, by name, else by ID.
fn carrier(doc: &Document) -> String {
    let who = &doc.chain.computers[0];
    match who.name.as_str() {
        "" => who.id.to_string(),
        name => name.to_string(),
    }
}

/// Whose a line's packets are that come from `a`, where this computer alone is to send them.
fn copy_words(a: Ipv4Addr, line: &Line) -> Words {
    entry!(Error, Stream, "{} sends {}, though only this computer is to: it carried the lines before, or its folder or disk is a copy of this one's. Switch it off, or see Dante out on the page", a, own(line))
}

/// Words of a subscription's that end in what a person does with one, for a line's channel. `other`: the
/// name that is at its address now.
fn right_one(words: Words, other: Option<&str>) -> Words {
    let words = match (words.without_end(crate::health::SAME_DEVICE), other) {
        (Ok(words), Some(other)) => {
            let other = line::name(other);
            return words.followed_by(entry!(
                Info,
                Stream,
                "If it is the same device, route {} to the channel",
                other
            ));
        }
        (Ok(words) | Err(words), _) => words,
    };
    match words.without_end(ROUTE_AGAIN) {
        Ok(words) => words.followed_by(entry!(
            Info,
            Stream,
            "If it is the right one, press {} at the block, in Dante out",
            RIGHT_ONE
        )),
        Err(words) => words,
    }
}

/// What a computer that stands by has to say of a line as the one at `a` sends it.
fn backs_words(line: &Line, a: Ipv4Addr, b: &Backs) -> Option<Words> {
    let name = &named(line);
    let mut out = Vec::new();
    let lacks = |c: &u16| b.silent & (1u8 << (c - 1)) != 0;
    for c in (1..=line.channels.min(8)).filter(lacks) {
        let stream = line.route(c).map_or("its source", |r| r.stream.as_str());
        out.push(entry!(
            Error,
            Stream,
            "{} sends {} with channel {} silent, and this computer has audio for it from {}: look at that computer's network",
            a,
            name,
            c,
            line::name(stream)
        ));
    }
    if let Some(n) = b.arrive {
        out.push(entry!(Error, Stream, "of 100 packets of {} from {} only {} arrive here: look at the network between them, that computer's first", name, a, n));
    }
    if let Some(ms) = b.late_ms {
        out.push(entry!(Error, Stream, "the packets of {} from {} are {} ms late, and a Dante receiver plays none of them: look at that computer's network and its load", name, a, ms));
    }
    if b.often {
        out.push(entry!(Error, Stream, "{} has been taken over from {} three times or more in ten minutes: that computer stands still again and again", name, a));
    }
    (!out.is_empty()).then(|| Words::joined(out))
}

/// A block by its name; a line of beta.8 that still has its receiver, and its receiver's.
fn named(line: &Line) -> Words {
    match line.receiver.name.as_str() {
        to if to.is_empty() || to == line.name => entry!(Info, Stream, "{}", own(line)),
        to => entry!(Info, Stream, "{} ({})", own(line), line::name(to)),
    }
}

/// A block's own name, for a sentence.
fn own(line: &Line) -> Marked<String> {
    line::name(line.name.clone())
}

fn removed(block: &Words) -> Words {
    entry!(Info, Control, "{} removed", block)
}

/// The first few of `all`, and how many more.
fn first_few(all: &[Words]) -> Words {
    let few = line::joined(&all[..all.len().min(NAMED)], ", ");
    match all.len() {
        n if n > NAMED => entry!(Info, Stream, "{} and {} more", few, n - NAMED),
        _ => entry!(Info, Stream, "{}", few),
    }
}

/// What a channel of a line carries, in words.
fn carries(line: &Line, channel: u16) -> Words {
    carried(line.route(channel).map(|r| (r.stream.as_str(), r.from)))
}

fn carried(source: Option<(&str, u16)>) -> Words {
    source.map_or("nothing".into(), |(stream, from)| {
        entry!(Info, Control, "{} channel {}", line::name(stream), from)
    })
}

/// What a document that was taken changed; and what of that took lines away.
fn changed_by(was: Option<&Document>, now: &Document) -> (Vec<Words>, Vec<Words>) {
    let (mut said, mut away) = (Vec::new(), Vec::new());
    for line in was.iter().flat_map(|d| &d.lines) {
        let Some(new) = now.line(line.uid) else {
            away.push(named(line));
            continue;
        };
        for c in 1..=line.channels {
            let (a, b) = (carries(line, c), carries(new, c));
            if a != b {
                said.push(channel_now(line, c, b, a));
            }
        }
        if line.receiver.device != new.receiver.device {
            said.push(entry!(Info, Control, "{} is for another unit", named(line)));
        }
        if line.delay_ms != new.delay_ms {
            said.push(delay_words(new));
        }
        let kept = |d: &Document| d.kept_lines.iter().filter(|l| l.uid == line.uid).count();
        if was.is_some_and(|d| kept(d) < kept(now)) {
            said.push(entry!(
                Warn,
                Control,
                "{} was changed on both computers",
                own(line)
            ));
        }
    }
    for line in &now.lines {
        if was.is_none_or(|d| d.line(line.uid).is_none()) {
            said.push(entry!(Info, Control, "{} added", named(line)));
        }
    }
    if let Some(was) = was {
        if was.chain.computers != now.chain.computers {
            said.push(carried_by(&carrier(now)));
        }
    }
    (said, away)
}

fn channel_now(line: &Line, c: u16, now: Words, was: Words) -> Words {
    entry!(
        Info,
        Control,
        "{} channel {}: {}, was {}",
        own(line),
        c,
        now,
        was
    )
}

/// "Stage amps: delay to Dante 10 ms".
fn delay_words(line: &Line) -> Words {
    entry!(
        Info,
        Control,
        "{}: delay to Dante {} ms",
        own(line),
        line.delay_ms
    )
}

fn carried_by(name: &str) -> Words {
    let name = line::name(name);
    entry!(Info, Control, "Dante output blocks are carried by {}", name)
}

fn not_taken(from: &Words) -> Words {
    entry!(
        Info,
        Control,
        "a document of the Dante output blocks from {} was not taken",
        from
    )
}

impl Core {
    /// A change of the lines that was refused leaves its reason in the history: the answer over AES70
    /// has a number and no words. The same one again, not more than once in [`SET_AGAIN_MS`].
    fn said<T>(
        &mut self,
        unix_ms: u64,
        what: impl Into<Words>,
        done: Result<T, Refused>,
    ) -> Result<T, Refused> {
        let of = done.as_ref().err().zip(self.lines.as_mut());
        let Some((e, l)) = of else {
            return done;
        };
        let why = e.line();
        let line = entry!(Warn, Control, "{}: {}", what.into(), why).at(why.level);
        // What a person asks for one after the other is no fault that repeats itself.
        let line = line.of_work();
        let again = |(was, t): &(Words, u64)| *was == line && unix_ms.abs_diff(*t) < SET_AGAIN_MS;
        if !l.refused.as_ref().is_some_and(again) {
            l.refused = Some((line.clone(), unix_ms));
            self.say(unix_ms, 0, line);
        }
        done
    }

    /// Carries Dante output blocks from here on, as `dante.toml` beside the patch file says. They
    /// go by the engine's device ID (are they this computer's to send?) and by the address that
    /// they leave from (which of the packets on their groups are its own?), so both are given here;
    /// a later change of address with [`Core::set_own_address`].
    pub fn carry_lines(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        identity: Identity,
        address: Ipv4Addr,
    ) {
        self.set_identity(identity);
        self.set_own_address(address);
        let own = Id(identity.aid);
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
            channels: BTreeMap::new(),
            remarks: BTreeMap::new(),
            watched: BTreeMap::new(),
            passed_ms: None,
            alerts: BTreeMap::new(),
            file: None,
            taken_away: Vec::new(),
            overtaken: Vec::new(),
            refused: None,
            unsaved: false,
            saved_ms: None,
            save_failing: None,
            told: BTreeMap::new(),
            peers: BTreeMap::new(),
            peer_joined: false,
            placement: Default::default(),
            heard: BTreeSet::new(),
            unsent: BTreeMap::new(),
            could: false,
            who: WhoSends::default(),
            who_ms: 0,
            last_seat: BTreeMap::new(),
            moving: BTreeMap::new(),
            rebalanced: None,
            behind_ms: None,
        });
        l.load();
        l.look_before();
        for word in l.store.take_words() {
            self.say(unix_ms, 0, word);
        }
        if let Some(d) = l.doc.as_mut().filter(|d| d.own_id != Some(own)) {
            // The folder came from another computer: this one is not that one.
            let was = d.own_id.replace(own);
            l.unsaved = true;
            if was.is_some() && !d.is_carried_by(own) {
                let line = "the Dante output blocks here were kept by another engine: this one sends none of them until it is chosen to";
                self.say(unix_ms, 0, Words::from(line).of(Area::File).at(Level::Warn));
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
            let saved = l.store.save(&copy);
            saved.map_err(|e| LineError::NotSaved(e.to_string()))?;
            (l.doc, l.unsaved, l.saved_ms) = (Some(copy), false, Some(now_ms));
            // Whoever changes something has the lines before them.
            l.file = None;
            l.overtaken.clear();
            if !std::mem::take(&mut l.taken_away).is_empty() {
                l.store.before_seen();
            }
            self.notices.push(Notice::Lines);
            self.follow_lines(now_ms, unix_ms);
        }
        Ok(out)
    }

    /// A Dante output block named `name`, of `channels`, sent by `home` while it is heard: this
    /// engine, one of the chain, or (where several carry the blocks) one found here. It is silent at
    /// first, with no receiver chosen: a person subscribes one to it in Dante Controller. Its number,
    /// address, session and SSRC are made here and never change. Not in the engine's first
    /// [`LOOK_FIRST_MS`], so that another system's numbers are heard first.
    pub fn add_block(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        name: &str,
        channels: u16,
        home: Id,
    ) -> Result<Id, Refused> {
        let made = self.make_block(now_ms, unix_ms, name, channels, home);
        self.said(unix_ms, "no Dante output block was added", made)
    }

    fn make_block(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        name: &str,
        channels: u16,
        home: Id,
    ) -> Result<Id, Refused> {
        if self.store.store_mode() == Mode::Pinned {
            return Err(Refused::Pinned);
        }
        let l = self.lines.as_mut().ok_or(LineError::NotHere)?;
        let wait = (l.since_ms + LOOK_FIRST_MS).saturating_sub(now_ms);
        if wait > 0 {
            return Err(LineError::Looking(wait.div_ceil(1_000)).into());
        }
        // It would be in this copy alone, and sent by nobody.
        let lines = l.doc.as_ref().filter(|d| !d.lines.is_empty());
        if let Some(doc) = lines.filter(|d| !d.is_carried_by(l.own)) {
            return Err(LineError::NotCarrier(carrier(doc)).into());
        }
        // One system makes blocks here. (One that has some here already goes on, whoever says what.)
        if lines.is_none() {
            let mut others = self.resolver.lines_elsewhere(self.own_address);
            if let Some((at, line)) = others.next() {
                let line = line.to_string();
                return Err(LineError::Elsewhere { at, line }.into());
            }
        }
        let origin = self.own_address.filter(|a| !a.is_unspecified());
        let origin = origin.ok_or(LineError::NoAddress)?;
        let home = self.block_home(home)?;
        let mut groups = self.sends.announced_groups();
        groups.extend(self.patch.sends.iter().map(|s| s.group));
        let sessions = self.patch.sends.iter().map(|s| s.session_id).collect();
        let announced = self.names_to_avoid();
        let most = self.most();
        let me = self.own_computer(home.id, crate::dante::document::Rank::None);
        let l = self.lines.as_mut().ok_or(LineError::NotHere)?;
        let system = self.patch.name.clone();
        // Without a block it is no system any more, whoever carried it; but for the numbers it gave.
        let mut nobodys = l.doc.as_ref().filter(|d| !d.is_carried_by(l.own));
        let last = nobodys.take().map(|d| d.last_number);
        let first = (l.doc.is_none() || last.is_some()) && l.not_read.is_none();
        let was = l.doc.clone().filter(|_| first);
        if first {
            // Not kept unless the block is.
            let mut new = Document::new(l.own, &system, &mut random_u64);
            new.last_number = last.unwrap_or(0);
            // It writes itself in with its kind and limits.
            if let Some(c) = new.chain.computers.first_mut().filter(|c| c.id == me.id) {
                (c.kind, c.max_blocks, c.max_channels) = (me.kind, me.max_blocks, me.max_channels);
            }
            l.doc = Some(new);
        }
        let made = self.edit_lines(now_ms, unix_ms, |doc, own| {
            let avoid = Avoid {
                groups,
                sessions,
                name: &|key| announced.get(key).cloned(),
            };
            doc.add_block(
                own,
                origin,
                name,
                channels,
                &home,
                most,
                &avoid,
                &mut random_u64,
            )
        });
        if made.is_err() && first {
            if let Some(l) = self.lines.as_mut() {
                l.doc = was;
            }
        }
        let uid = made?;
        self.say_line(unix_ms, uid, |l| {
            entry!(
                Info,
                Control,
                "{} added, {} channels: silent until something is routed to it",
                own(l),
                l.channels
            )
        });
        Ok(uid)
    }

    /// The engine that is to send a new block: this one; one of the chain, as it tells of itself;
    /// or, where several carry the blocks, one found here, which joins the chain's end.
    fn block_home(&self, home: Id) -> Result<Computer, LineError> {
        let l = self.lines.as_ref().ok_or(LineError::NotHere)?;
        let chain = l.doc.iter().flat_map(|d| &d.chain.computers);
        if let Some(c) = chain.clone().find(|c| c.id == home) {
            return Ok(self.as_told(l, c));
        }
        if home == l.own {
            return Ok(self.own_computer(home, crate::dante::document::Rank::None));
        }
        let found = self.engines.iter().find(|e| Id(e.aid) == home);
        let found = found.ok_or(LineError::NobodyHere)?;
        Ok(Computer {
            id: home,
            name: found.name.clone(),
            ..Computer::default()
        })
    }

    /// The names a block's must not be like: every stream announced, and the patch's sends; not the
    /// announcements of this system's own blocks, whose names the document has.
    fn names_to_avoid(&self) -> BTreeMap<String, String> {
        let doc = self.lines.as_ref().and_then(|l| l.doc.as_ref());
        let own = doc.into_iter().flat_map(|d| &d.lines);
        let ours = own.map(|l| (l.origin, l.session_id)).collect();
        let mut all = self.resolver.names_but(&ours);
        let sends = self
            .patch
            .sends
            .iter()
            .map(|s| (name_key(&s.name), s.name.clone()));
        all.extend(sends);
        all
    }

    /// What this engine sends and takes at most, by its profile.
    fn most(&self) -> Most {
        let p = self.patch.profile;
        Most {
            audio: p.line_audio_bytes(),
            sources: p.line_sources(),
            lines: p.blocks(),
            bytes: p.document_bytes(),
            blocks: p.blocks(),
            channels: p.block_channels(),
        }
    }

    /// What Dante Controller lists the block by from now on: its session's name. A receiver
    /// subscribed to it keeps its subscription (Task 0, T-B2), so nothing is asked first.
    pub fn rename_block(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        uid: Id,
        name: &str,
    ) -> Result<(), Refused> {
        let announced = self.names_to_avoid();
        let was = self.block_name(uid);
        let done = self.edit_lines(now_ms, unix_ms, |doc, own| {
            let avoid = Avoid {
                groups: BTreeSet::new(),
                sessions: Vec::new(),
                name: &|key| announced.get(key).cloned(),
            };
            doc.rename_block(own, uid, name, &avoid)
        });
        let what = self.block_words(&was, "was not renamed".into());
        if self.said(unix_ms, what, done)? {
            let was = was.unwrap_or_default();
            self.say_line(unix_ms, uid, |l| {
                entry!(Info, Control, "{} renamed {}", line::name(was), own(l))
            });
        }
        Ok(())
    }

    /// The label of channel `channel` (from 1) of a block: a person's name for what it carries,
    /// in its description; "" takes it away. (Core::set_label is an object's label.)
    pub fn set_block_label(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        uid: Id,
        channel: u16,
        label: &str,
    ) -> Result<(), Refused> {
        let was = self.block_name(uid);
        let done = self.edit_lines(now_ms, unix_ms, |doc, own| {
            doc.set_label(own, uid, channel, label)
        });
        let what = self.block_words(
            &was,
            entry!(Info, Control, "channel {} was not labelled", channel),
        );
        if self.said(unix_ms, what, done)? {
            self.say_line(unix_ms, uid, |l| match label {
                "" => entry!(Info, Control, "{} channel {}: no label", own(l), channel),
                _ => entry!(
                    Info,
                    Control,
                    "{} channel {} labelled {}",
                    own(l),
                    channel,
                    line::name(label)
                ),
            });
        }
        Ok(())
    }

    /// The engine of the chain that sends the block while it is heard, if it has room.
    pub fn set_block_home(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        uid: Id,
        home: Id,
    ) -> Result<(), Refused> {
        let was = self.block_name(uid);
        let told = self.lines.as_ref().and_then(|l| {
            let mut chain = l.doc.iter().flat_map(|d| &d.chain.computers);
            Some(self.as_told(l, chain.find(|c| c.id == home)?).limits())
        });
        let done = self.edit_lines(now_ms, unix_ms, |doc, own| {
            doc.set_home(own, uid, home, told)
        });
        let what = self.block_words(&was, "was not given another home".into());
        if self.said(unix_ms, what, done)? {
            let name = self.computer_name(home);
            self.say_line(unix_ms, uid, |l| {
                entry!(
                    Info,
                    Control,
                    "{}: its home is {}",
                    own(l),
                    line::name(name)
                )
            });
        }
        Ok(())
    }

    fn block_name(&self, uid: Id) -> Option<String> {
        let doc = self.lines.as_ref().and_then(|l| l.doc.as_ref());
        doc.and_then(|d| d.line(uid)).map(|l| l.name.clone())
    }

    /// "Stage amps was not renamed", or of a block that is not there.
    fn block_words(&self, name: &Option<String>, what: Words) -> Words {
        match name {
            Some(n) => entry!(Info, Control, "{} {}", line::name(n.clone()), what),
            None => entry!(Info, Control, "a Dante output block {}", what),
        }
    }

    pub fn remove_line(&mut self, now_ms: u64, unix_ms: u64, uid: Id) -> Result<(), Refused> {
        let gone = self.edit_lines(now_ms, unix_ms, |doc, _| doc.remove_line(uid));
        let gone = self.said(unix_ms, "the Dante output block was not removed", gone)?;
        self.say(unix_ms, 0, entry!(Info, Control, "{} removed", own(&gone)));
        Ok(())
    }

    /// What a channel of a line carries from now on; None: silence. The source it has, given
    /// again, says that the unit found for it now is the right one, as routing a subscription again
    /// does ([`Resolver::accept`]). Another channel of it says nothing of that.
    ///
    /// Of two devices with one name the lines carry one: the other is refused while the first is
    /// carried elsewhere and there. Where that one has gone, every channel that had it gets the one
    /// picked, and each is said.
    pub fn route_line(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        uid: Id,
        channel: u16,
        source: Option<LineSource>,
    ) -> Result<(), Refused> {
        let doc = self.lines.as_ref().and_then(|l| l.doc.as_ref());
        let what = match doc.and_then(|d| d.line(uid)) {
            Some(l) => entry!(
                Info,
                Control,
                "{} channel {} was not changed",
                own(l),
                channel
            ),
            None => "a Dante output block's channel was not changed".into(),
        };
        let done = self.change_route(now_ms, unix_ms, uid, channel, source);
        self.said(unix_ms, what, done)
    }

    fn change_route(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        uid: Id,
        channel: u16,
        source: Option<LineSource>,
    ) -> Result<(), Refused> {
        let most = self.patch.profile.line_sources();
        let audio = self.patch.profile.line_audio_bytes();
        if source.as_ref().is_some_and(|s| self.is_a_line(s)) {
            return Err(LineError::Loop.into());
        }
        let words = carried(source.as_ref().map(|s| (s.stream.as_str(), s.from)));
        let given = source.clone();
        // Of two devices with one name, a person picked the other one.
        let (other, moved) = match &source {
            Some(s) => self.another_picked(uid, channel, s)?,
            None => (false, Vec::new()),
        };
        let its = source.as_ref().zip(self.lines.as_ref());
        let moved_to = its.map(|(s, l)| self.moved_to(l, &s.stream));
        let moved_to = moved_to.unwrap_or_default();
        let several = moved_to.len() > 1;
        let moved_to = moved_to.first().filter(|_| !several).map(|s| s.to_sdp());
        let mut again = false;
        let changed = self.edit_lines(now_ms, unix_ms, |doc, own| {
            let had = doc.line(uid).and_then(|l| l.route(channel));
            let had = had.map(|r| (r.stream.clone(), r.from));
            again = given.is_some_and(|s| had == Some((s.stream, s.from)));
            let had = doc.audio_bytes();
            let unit = source.as_ref().and_then(|s| doc.known_of(&s.stream).0);
            let changed = doc.set_route(own, uid, channel, source.clone(), most)?;
            // Which of several is meant is not said by that: nothing is forgotten for it.
            if let Some((s, unit)) = source.as_ref().zip(unit).filter(|_| again && several) {
                doc.learn_source(&s.stream, Some(&unit), None);
            }
            match doc.audio_bytes() {
                needs if needs > audio.max(had) => {
                    let most = audio;
                    Err(LineError::NoRoom { needs, most })
                }
                _ => Ok(changed),
            }
        })?;
        if !changed {
            return Ok(());
        }
        self.say_line(unix_ms, uid, |l| {
            entry!(Info, Control, "{} channel {}: {}", own(l), channel, words)
        });
        for line in moved {
            self.say(unix_ms, 0, line);
        }
        // The one whose new address the alert gave, and by that.
        let mut other = other;
        if let Some((s, to)) = source.as_ref().zip(moved_to).filter(|_| again) {
            let doc = self.lines.as_mut().and_then(|l| l.doc.as_mut());
            if let Some((doc, unit)) = doc.zip(unit_described(None, &to)) {
                other = doc.learn_source(&s.stream, Some(&unit), Some(&to));
            }
            if let Some(l) = self.lines.as_mut().filter(|_| other) {
                (l.unsaved, l.saved_ms) = (true, None);
            }
        }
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
        } else if let Some(id) = sources.get(&name).filter(|_| !several).map(|s| s.id) {
            self.keep_unit(now_ms, &name, id);
            self.on_lines(now_ms, unix_ms, |r| r.accept(now_ms, id));
        }
        Ok(())
    }

    /// The unit of a source that plays, given again, back into the document, which forgot it for that word:
    /// the resolver tells it only when it changes.
    fn keep_unit(&mut self, now_ms: u64, name: &str, id: u32) {
        let state = self.resolver_of(id).state(id);
        let plays = state.is_some_and(|s| s.fine == Fine::Receiving);
        let Some(mut l) = self.lines.take() else {
            return;
        };
        let its = l.sources.get(name);
        let unit = its.and_then(|s| s.unit.clone()).filter(|_| plays);
        // One that a gateway announces is known by its description, silent or not.
        let sdp = || l.doc.as_ref().and_then(|d| d.known_of(name).1);
        let by_sdp = || sdp().filter(|_| !plays && its.is_some_and(|s| s.by_sdp));
        let unit = unit.or_else(|| unit_described(None, &by_sdp()?));
        if let Some((unit, doc)) = unit.zip(l.doc.as_mut()) {
            if doc.learn_source(name, Some(&unit), None) {
                (l.unsaved, l.saved_ms) = (true, None);
                self.save_learned(&mut l, now_ms);
            }
        }
        self.lines = Some(l);
    }

    /// Where a silent source is announced now that has left its address, and is not followed by itself: a
    /// gateway says so, whose word is no unit's. The one of them is accepted by the source given again; of
    /// several a person has to pick.
    fn moved_to(&self, l: &Lines, stream: &str) -> Vec<anyway_stream_proto::sdp::StreamInfo> {
        let sub = l.sources.get(stream).map(|s| s.id);
        let resolver = sub.map(|id| (id, self.resolver_of(id)));
        let its = resolver.and_then(|(id, r)| Some((r.state(id)?, r.joined(id)?.0)));
        let Some((state, at)) = its.filter(|(s, _)| s.fine == Fine::Missing) else {
            return Vec::new();
        };
        if state.announced_at.is_none() && not_played(stream, state).is_some() {
            return Vec::new();
        }
        let mut all: Vec<&anyway_stream_proto::sdp::StreamInfo> = Vec::new();
        for s in self.resolver.announced_as(stream) {
            if (s.destination, s.port) == (at.destination, at.port) {
                return Vec::new();
            }
            let same = |x: &&anyway_stream_proto::sdp::StreamInfo| {
                (x.origin, x.session_id) == (s.origin, s.session_id)
            };
            if !all.iter().any(same) {
                all.push(s);
            }
        }
        let lines = self.sessions_of(l.doc.as_ref());
        all.retain(|s| !lines.contains(&(s.origin, s.session_id)));
        let by_another = |s: &&anyway_stream_proto::sdp::StreamInfo| {
            let session = (s.origin, s.session_id);
            self.resolver.is_announced_by_another(stream, session)
        };
        if state.announced_at.is_none() && !all.iter().any(by_another) {
            return Vec::new();
        }
        all.into_iter().cloned().collect()
    }

    /// [`Core::moved_to`], in words.
    fn moved_words(&self, l: &Lines, stream: &str) -> Option<Words> {
        let name = &line::name(stream);
        let text = |at: &Words| {
            entry!(
                Error,
                Stream,
                "{} is announced at {} now, and nothing is received at the address it was set to",
                name,
                at
            )
        };
        let at = |s: &anyway_stream_proto::sdp::StreamInfo| {
            entry!(Error, Stream, "{}:{}", s.destination, s.port)
        };
        match self.moved_to(l, stream).as_slice() {
            [] => None,
            [one] => Some(entry!(Error, Stream, "{}. {}", text(&at(one)), ROUTE_AGAIN)),
            several => {
                let all: Vec<Words> = several.iter().take(NAMED).map(at).collect();
                Some(entry!(
                    Error,
                    Stream,
                    "{}: route the right one to the channel",
                    text(&entry!(Error, Stream, "{}", line::joined(&all, " and at ")))
                ))
            }
        }
    }

    /// Whether what a person picked is one of the lines, whatever it is announced as: by its own session, or
    /// its address; not by what else is announced under its name, which anybody may.
    fn is_a_line(&self, s: &LineSource) -> bool {
        let (groups, sessions) = (self.line_groups(), self.line_sessions());
        let doc = self.lines.as_ref().and_then(|l| l.doc.as_ref());
        let known = || doc.and_then(|d| d.known_session(&s.stream));
        let picked = session_of(s.sdp.as_deref()).or_else(known);
        if let Some(p) = picked {
            // (Its address, [`Document::set_route`] looks at.)
            return sessions.contains(&p);
        }
        self.resolver.announced_as(&s.stream).any(|a| {
            groups.contains(&a.destination) || sessions.contains(&(a.origin, a.session_id))
        })
    }

    /// Whether `s`, picked for a channel, is another device than the one of its name that the lines
    /// have; and what is to be said of the other channels that get it too. Refused while the first
    /// is there and carried on one of them.
    fn another_picked(
        &self,
        uid: Id,
        channel: u16,
        s: &LineSource,
    ) -> Result<(bool, Vec<Words>), LineError> {
        let lines = self.lines.as_ref();
        let known = lines.and_then(|l| Some((l, l.doc.as_ref()?)));
        let known = known.and_then(|(l, d)| Some((l, d, d.known_session(&s.stream)?)));
        let picked = session_of(s.sdp.as_deref());
        let Some(((l, doc, was), picked)) = known.zip(picked).filter(|(k, p)| k.2 != *p) else {
            return Ok((false, Vec::new()));
        };
        let mut others: Vec<(&Line, u16)> = Vec::new();
        for line in &doc.lines {
            let its = line.routes.iter().filter(|r| r.stream == s.stream);
            let its = its.map(|r| (line, r.channel));
            others.extend(its.filter(|(line, c)| (line.uid, *c) != (uid, channel)));
        }
        // The one accepted, which is back after a spare; or the first one has gone, and is not heard
        // either.
        let unit = doc.known_of(&s.stream).0.and_then(|u| Unit::parse(&u));
        let back = unit.is_some_and(|u| {
            let its = self.resolver.announced_by_unit(&s.stream, &u);
            u.session == Some(picked) || its.is_some_and(|a| (a.origin, a.session_id) == picked)
        });
        let mut announced = self.resolver.announced_as(&s.stream);
        let there = announced.any(|a| (a.origin, a.session_id) == was);
        let sent = |(line, c): &(&Line, u16)| {
            let states = l.channels.get(&line.uid);
            states.and_then(|s| s.get(usize::from(*c) - 1)) == Some(&SourceState::Sent)
        };
        if let Some((line, _)) = others.first().filter(|_| !back) {
            if there || others.iter().any(sent) {
                return Err(LineError::Namesake {
                    line: line.name.clone(),
                    stream: s.stream.clone(),
                    at: was.0,
                });
            }
        }
        let say = |(line, c): &(&Line, u16)| {
            entry!(
                Info,
                Control,
                "{} channel {}: {} is the one at {} now, was the one at {}",
                own(line),
                c,
                line::name(&s.stream),
                picked.0,
                was.0
            )
        };
        Ok((true, others.iter().map(say).collect()))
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

    /// A person's word that the line's receiver is set up in Dante Controller, or is not. It is kept with
    /// the line, so that every browser knows it, and a computer that takes the lines over. Nobody checks
    /// it, and nothing says for it that the receiver plays. (Over AES70 it needs Anyway Control's
    /// SetDanteSetUp; until then nothing calls it, and the page's browser keeps the word.)
    pub fn say_line_set_up(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        uid: Id,
        set_up: bool,
    ) -> Result<(), Refused> {
        let done = self.edit_lines(now_ms, unix_ms, |doc, own| doc.say_set_up(own, uid, set_up));
        if self.said(unix_ms, "the Dante output block was not changed", done)? {
            self.say_line(unix_ms, uid, |l| match set_up {
                true => entry!(
                    Info,
                    Control,
                    "{}: set up in Dante Controller, as a person said",
                    own(l)
                ),
                false => entry!(
                    Info,
                    Control,
                    "{}: to be set up in Dante Controller",
                    own(l)
                ),
            });
        }
        Ok(())
    }

    /// A block's delay, 5 or 10 ms, from a source's timestamp to its receivers' output: that block
    /// alone is opened again (the same session), with a short gap; the others play on.
    pub fn set_block_delay(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        uid: Id,
        ms: u16,
    ) -> Result<(), Refused> {
        let was = self.block_name(uid);
        let done = self.edit_lines(now_ms, unix_ms, |doc, own| {
            doc.set_block_delay(own, uid, ms)
        });
        let what = self.block_words(&was, "was not given another delay".into());
        if self.said(unix_ms, what, done)? {
            self.say_line(unix_ms, uid, delay_words);
        }
        Ok(())
    }

    /// The computer that carries the lines, without a look at who sends them ([`Core::choose_carrier`]).
    pub fn set_line_carriers(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        computers: Vec<Computer>,
    ) -> Result<(), Refused> {
        let name = computers.first().map(|c| c.name.clone());
        let most = self.patch.profile;
        let done = self.edit_lines(now_ms, unix_ms, |doc, own| {
            let comes = !doc.is_carried_by(own) && computers.iter().any(|c| c.id == own);
            let (lines, sources) = (doc.lines.len(), doc.streams().len());
            if comes && lines > most.blocks() {
                let of = most.blocks();
                return Err(LineError::LinesPast { lines, of });
            }
            if comes && sources > most.line_sources() {
                let of = most.line_sources();
                return Err(LineError::SourcesPast { sources, of });
            }
            let (needs, most) = (doc.audio_bytes(), most.line_audio_bytes());
            if comes && needs > most {
                return Err(LineError::NoRoom { needs, most });
            }
            // One carries them all: their home with it.
            if let [one] = computers.as_slice() {
                doc.home_all_on(own, one.id);
            }
            doc.set_chain(own, computers)
        });
        self.said(
            unix_ms,
            "who carries the Dante output blocks was not changed",
            done,
        )?;
        let name = name.unwrap_or_default();
        self.say(unix_ms, 0, carried_by(&name));
        Ok(())
    }

    /// The one computer that carries the lines from here on, by its ID: this one, or one that is found here.
    /// Not this one while another is heard sending them: there would be two.
    pub fn choose_carrier(&mut self, now_ms: u64, unix_ms: u64, id: Id) -> Result<(), Refused> {
        let may = self.may_carry(now_ms, id).map_err(Refused::from);
        self.said(
            unix_ms,
            "who carries the Dante output blocks was not changed",
            may,
        )?;
        let name = self.computer_name(id);
        self.set_line_carriers(
            now_ms,
            unix_ms,
            vec![Computer {
                id,
                name,
                ..Computer::default()
            }],
        )
    }

    fn may_carry(&self, now_ms: u64, id: Id) -> Result<(), LineError> {
        let l = self.lines.as_ref().ok_or(LineError::NotHere)?;
        if id != l.own {
            let found = self.engines.iter().any(|e| Id(e.aid) == id);
            return found.then_some(()).ok_or(LineError::NobodyHere);
        }
        // What it listens to tells, not what is announced: that stands for minutes after a power cut.
        let heard = l
            .watched
            .values()
            .filter_map(|w| w.from.filter(|_| w.empty == 0));
        if let Some(at) = heard.min() {
            return Err(LineError::StillSent(at));
        }
        let first = l.watched.values().any(|w| w.window_ms.is_none());
        let wait = self.lines_wait_s(now_ms);
        (!first || wait == 0)
            .then_some(())
            .ok_or(LineError::Looking(wait))
    }

    /// Another computer's copy of the document, joined with this one's; whose holds now. What it
    /// changes is said, line by line, and lines that it takes away are an alert, with the document
    /// before it kept beside the file.
    pub fn take_lines(&mut self, now_ms: u64, unix_ms: u64, text: &str) -> Result<Holds, Refused> {
        let from = self.document_from();
        self.take_lines_from(now_ms, unix_ms, text, from)
    }

    /// As [`Core::take_lines`], of a document from `from`: another engine of the chain, by its name.
    fn take_lines_from(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        text: &str,
        from: Words,
    ) -> Result<Holds, Refused> {
        let done = self.take_document(now_ms, unix_ms, text, &from);
        self.said(unix_ms, not_taken(&from), done)
    }

    /// Who gives a document.
    fn document_from(&self) -> Words {
        let who = remote_session(&self.who);
        who.map_or("another computer".into(), |who| {
            entry!(Info, Control, "{}", line::person(who))
        })
    }

    fn take_document(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        text: &str,
        from: &Words,
    ) -> Result<Holds, Refused> {
        if self.store.store_mode() == Mode::Pinned {
            return Err(Refused::Pinned);
        }
        let most = self.most();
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
            true => Ok(false),
            false => l.store.keep_before(),
        };
        let saved = kept.and_then(|new| {
            let saved = l.store.save(&doc);
            if saved.is_err() && new {
                l.store.drop_before();
            }
            saved
        });
        saved.map_err(|e| LineError::NotSaved(e.to_string()))?;
        (l.unsaved, l.saved_ms, l.file) = (false, Some(now_ms), None);
        if !away.is_empty() {
            let text = entry!(
                Info,
                File,
                "{} removed, by a document from {}",
                first_few(&away),
                from
            );
            l.taken_away.push(text);
        }
        for text in l.doc.iter().flat_map(|was| overtaken(was, &doc, l.own)) {
            if !l.overtaken.contains(&text) {
                l.overtaken.push(text);
            }
        }
        // A person accepted another unit there, or picked the other device of its name: its source is
        // received anew, as that one's; by its description, where it is announced.
        let mut doc = doc;
        let mut another = Vec::new();
        for (name, s) in &l.sources {
            let given = doc.known_of(name).0;
            let unit = given.as_deref().and_then(Unit::parse);
            let its = unit
                .as_ref()
                .and_then(|u| self.resolver.announced_by_unit(name, u));
            let had = l.doc.as_ref().and_then(|d| d.known_session(name));
            let elsewhere = its.is_some_and(|i| had.is_some_and(|h| h != (i.origin, i.session_id)));
            // Picked there by its description, and heard by nobody yet: not announced here either, so
            // the one that plays goes on, and is known for another.
            let unheard = unit.as_ref().is_some_and(|u| {
                let bare = u.device.is_none() && u.from.is_none();
                bare && u.session.is_some() && u.session != had
            });
            let picked = (elsewhere || unheard) && given != s.unit;
            if picked || is_another_unit(given.as_deref(), s.unit.as_deref()) {
                let sdp = its.map(|s| s.to_sdp());
                l.unsaved |= doc.learn_source(name, None, sdp.as_deref());
                another.push(name.clone());
            }
        }
        l.doc = Some(doc);
        self.notices.push(Notice::Lines);
        said.splice(0..0, away.iter().map(removed));
        let more = said.len().saturating_sub(8 * NAMED);
        said.truncate(8 * NAMED);
        said.extend((more > 0).then(|| entry!(Info, Control, "{} more changes", more)));
        for line in said {
            let line = entry!(Warn, Control, "a document from {}: {}", from, line);
            self.say(unix_ms, 0, line.of_work());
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

    /// Whether the audio of subscription `id` is for the Dante output blocks: it has no place in
    /// the patch, no map and no player.
    pub fn is_line_source(&self, id: u32) -> bool {
        self.line_sources.contains_key(&id)
    }

    /// Whether this engine has Dante output blocks to send, now or as soon as it may: it needs a
    /// PTP clock for them as for an enabled send, and no input device.
    pub fn sends_lines(&self) -> bool {
        !self.line_names.is_empty()
    }

    /// The channels, from 1, that the lines this engine sends carry of the source of subscription
    /// `id`: what the runner is to keep of its audio.
    pub fn line_source_channels(&self, id: u32) -> Vec<u16> {
        let name = self.line_sources.get(&id);
        let Some((l, name)) = self.lines.as_ref().zip(name) else {
            return Vec::new();
        };
        let sent = l.doc.iter().flat_map(|d| &d.lines);
        let sent = sent.filter(|line| l.sent.contains(&line.uid));
        let its = sent.flat_map(|line| &line.routes);
        let its: BTreeSet<u16> = its.filter(|r| r.stream == *name).map(|r| r.from).collect();
        its.into_iter().collect()
    }

    /// What each channel of a line is to carry: the subscription and the channel, from 1. Of one that
    /// this engine does not send now too, for what it would have ([`Core::line_heard`]).
    pub fn line_carries_of(&self, id: u32) -> &[Option<(u32, u16)>] {
        self.line_routes.get(&id).map_or(&[], Vec::as_slice)
    }

    /// What each channel of an open line puts on the network, once a pass and before the pass's
    /// [`Core::send_report`]: without it no channel of it counts as sent.
    pub fn line_carries(&mut self, now_ms: u64, id: u32, generation: u64, channels: &[Carried]) {
        self.sends.line_carries(now_ms, id, generation, channels);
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
                SourceState::Sent => {
                    let some = match self.goes(l, line, r) {
                        Goes::Out(some) => some,
                        _ => None,
                    };
                    let doubt = self.in_doubt(l, &r.stream).or(some);
                    doubt.or_else(|| self.of_two(l, &r.stream))
                }
                _ => self.why_silent(l, line, r, state),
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
            alerts_at: l.ids.get(&line.uid).copied(),
            send: send.and_then(|id| self.sends.state(*id)),
            shared: match who {
                OnLine::Taken(a) => Some((a, false)),
                OnLine::Intruder(a) | OnLine::Beside(a) => Some((a, true)),
                OnLine::Ours | OnLine::Standby(_) | OnLine::Waits => None,
            },
            standby: match who {
                OnLine::Standby(a) => Some(a),
                _ => None,
            },
            why: whole.find(told).map(|r| r.why),
            channels: channels.collect(),
            name: &line.name,
            labels: &line.labels,
            delay_ms: line.delay_ms,
            home: line.home,
            name_taken: l
                .doc
                .as_ref()
                .is_some_and(|d| self.name_elsewhere(d, line).is_some() || twin(d, line).is_some()),
            acceptable: (1..=line.channels)
                .map(|c| {
                    line.route(c)
                        .is_some_and(|r| self.is_acceptable(l, line, r))
                })
                .collect(),
            two_versions: l.doc.as_ref().is_some_and(|d| {
                let mut kept = d.kept_lines.iter().filter(|k| k.uid == line.uid);
                kept.any(|k| !k.says_the_same(line))
            }),
        }
    }

    /// Whether the source of route `r`, given again, plays, or is in doubt no more.
    fn is_acceptable(&self, l: &Lines, line: &Line, r: &Route) -> bool {
        let states = l.channels.get(&line.uid);
        match states.and_then(|s| s.get(usize::from(r.channel) - 1)) {
            Some(SourceState::Sent) => self.in_doubt(l, &r.stream).is_some(),
            Some(SourceState::Silent) => {
                let sub = l.sources.get(&r.stream);
                let state = sub.and_then(|s| self.resolver_of(s.id).state(s.id));
                let moved = self.moved_words(l, &r.stream);
                let why = moved.or_else(|| state.and_then(|st| not_played(&r.stream, st)));
                why.is_some_and(|w| w.ends_with(ROUTE_AGAIN))
            }
            _ => false,
        }
    }

    /// Where another system announces a block of a name like this block's ([`name_key`]): Dante
    /// Controller would list the two alike. A block by its own description's words, not by its name.
    fn name_elsewhere(&self, doc: &Document, line: &Line) -> Option<Ipv4Addr> {
        let key = name_key(&line.name);
        let mut others = self.resolver.blocks_named(&key).map(|s| s.destination);
        others.find(|at| !doc.lines.iter().any(|l| l.group == *at))
    }

    /// For how many seconds more no line can be added: other systems' are looked for first.
    pub fn lines_wait_s(&self, now_ms: u64) -> u64 {
        let l = self.lines.as_ref();
        let wait = l.map_or(0, |l| (l.since_ms + LOOK_FIRST_MS).saturating_sub(now_ms));
        wait.div_ceil(1_000)
    }

    /// The computers that carry the lines, and what is known of each.
    pub fn line_carriers(&self, now_ms: u64) -> Vec<(Computer, Carrier)> {
        let l = self.lines.as_ref();
        l.map_or_else(Vec::new, |l| self.carriers_of(&self.heard_of(l, now_ms)))
    }

    /// [`Core::line_carriers`], with the presences heard.
    fn carriers_of(
        &self,
        presences: &BTreeMap<Id, crate::dante::peers::Presence>,
    ) -> Vec<(Computer, Carrier)> {
        let Some((l, doc)) = self.lines.as_ref().and_then(|l| Some((l, l.doc.as_ref()?))) else {
            return Vec::new();
        };
        let at = |id: Id| self.engines.iter().find(|e| Id(e.aid) == id);
        let sends_here = |id: &u32| {
            let send = self.sends.state(*id);
            send.is_some_and(|s| s.fine == crate::send_state::SendFine::Sending)
        };
        let own = l.ids.values().any(sends_here);
        // Whom this one stands by for, by address.
        let sender = l
            .ids
            .values()
            .find_map(|id| match self.sends.line_who(*id) {
                OnLine::Standby(a) => Some(a),
                _ => None,
            });
        let heard = l
            .watched
            .values()
            .any(|w| w.heard && w.empty < WATCHED_EMPTY);
        let state = |c: &Computer| {
            if c.id == l.own {
                return match (own, self.sends.can_send_lines()) {
                    (true, _) => Carrier::Sends,
                    (false, true) => Carrier::Ready,
                    (false, false) => Carrier::Unknown,
                };
            }
            // By its own word, where it is read.
            if let Some(p) = presences.get(&c.id) {
                return match (p.sending.is_empty(), p.cannot_send) {
                    (false, _) => Carrier::Sends,
                    (true, false) => Carrier::Ready,
                    (true, true) => Carrier::Unknown,
                };
            }
            let alone = doc.chain.computers.len() == 1;
            match at(c.id) {
                _ if alone && heard => Carrier::Sends,
                Some(e) if sender.is_some_and(|a| e.addresses.contains(&a)) => Carrier::Sends,
                Some(_) => Carrier::Unknown,
                None => Carrier::NotHere,
            }
        };
        let all = doc.chain.computers.iter();
        all.map(|c| (self.as_told(l, c), state(c))).collect()
    }

    /// The engine that is to send block `uid`, as of the last pass.
    pub fn block_seat(&self, uid: Id) -> Option<Id> {
        let l = self.lines.as_ref()?;
        l.placement.seats.get(&uid).copied()
    }

    /// This engine's device ID, as the blocks know it; None where it carries none.
    pub fn own_line_id(&self) -> Option<Id> {
        self.lines.as_ref().map(|l| l.own)
    }

    /// A computer's name by its device ID: this one's own, one found, or as the lines have it.
    pub fn computer_name(&self, id: Id) -> String {
        if self.lines.as_ref().is_some_and(|l| l.own == id) {
            return self.patch.name.clone();
        }
        let found = self.engines.iter().find(|e| Id(e.aid) == id);
        let doc = self.lines.as_ref().and_then(|l| l.doc.as_ref());
        let known = doc.and_then(|d| d.chain.computers.iter().find(|c| c.id == id));
        let name = found.map(|e| &e.name).or(known.map(|c| &c.name));
        name.cloned().unwrap_or_default()
    }

    /// A change that was refused before the lines saw it, in the history as those they refuse.
    #[cfg(feature = "engine")]
    pub(crate) fn line_refused(&mut self, unix_ms: u64, e: Refused) -> Refused {
        let what = "the Dante output blocks were not changed";
        match self.said::<()>(unix_ms, what, Err(e)) {
            Err(e) => e,
            Ok(()) => LineError::NotHere.into(),
        }
    }

    /// Everything there is to say of a line's sound now: why nothing of it is heard, or why a channel
    /// of it is silent, or who else sends there. Nothing where it is sent whole, by this computer or
    /// by another of the system.
    fn remarks(&self, l: &Lines, line: &Line) -> Vec<Remark> {
        let name = &own(line);
        let silent = |why: Words, all, after_ms| Remark {
            channel: 0,
            kind: AlertKind::LineSilent,
            all,
            silent: true,
            after_ms,
            why,
        };
        let shared = |why: Words, silent, after_ms| Remark {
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
            // Another computer's, which is heard sending it.
            let others = doc.chain.rules == RULES;
            let now = l.passed_ms.unwrap_or(l.since_ms);
            let watch = l.watched.get(&line.uid).filter(|w| {
                let told = w.window_ms.map(|t| now.saturating_sub(t));
                told.is_some_and(|ms| ms <= 3 * LINE_WATCH_MS)
            });
            let after_ms = match watch.filter(|_| others) {
                Some(w) if w.empty < WATCHED_EMPTY => return Vec::new(),
                // At a start the computers of a system come up one after the other.
                Some(w) => {
                    let first = l.since_ms + LOOK_FIRST_MS + LINE_SILENT_MS;
                    if !w.heard && now < first {
                        return Vec::new();
                    }
                    0
                }
                // Nothing listens here: by its announcement, which comes about every 30 s, and
                // stands for minutes after it has gone.
                None if others => {
                    let own = self.own_address;
                    let mut senders = self.resolver.senders_at(line.group, line.session_id);
                    if senders.any(|a| Some(a) != own) {
                        return Vec::new();
                    }
                    LOOK_FIRST_MS + LINE_SILENT_MS
                }
                None => LINE_SILENT_MS,
            };
            let mine = doc
                .chain
                .computers
                .iter()
                .any(|c| c.name == self.patch.name);
            let its = doc.chain.computers.first().map(|c| c.id);
            let found = self.engines.iter().any(|e| Some(Id(e.aid)) == its);
            let heard = |w: &Watch| w.heard && w.empty < WATCHED_EMPTY;
            // One alone in the chain that is heard sending is not offline, whatever its presence says.
            let alone = doc.chain.computers.len() == 1 && l.watched.values().any(heard);
            let offline = self.silent_words(l, line).filter(|_| !mine && !alone);
            let why = if !others {
                why
            } else if l.watched.values().any(heard) && offline.is_none() {
                let who = line::name(carrier(doc));
                entry!(Error, Stream, "{} sends other Dante output blocks and not this one, which its copy of them may not have: look there", who)
            } else if let Some(why) = offline {
                why
            } else if found {
                entry!(
                    Error,
                    Stream,
                    "{}, and nothing is heard from it: switch it on, look there, or {}",
                    why,
                    ADD_HERE
                )
            } else if mine {
                entry!(Error, Stream, "{}, by that computer's ID, which is not this one's (it was set up again, or the folder is a copy): {}", why, ADD_HERE)
            } else {
                entry!(
                    Error,
                    Stream,
                    "{}, and it is not heard on the network: switch it on, or {}",
                    why,
                    ADD_HERE
                )
            };
            return vec![silent(why, true, after_ms)];
        }
        // Nobody can send it: said alike on every engine of the chain.
        if let Some(why) = self.silent_words(l, line) {
            return vec![silent(why, false, LINE_SILENT_MS)];
        }
        // Another engine's to send, which this one does not back up, or has no room to.
        let sent = l.sent.contains(&line.uid);
        let seat = l.placement.seats.get(&line.uid);
        if !sent && seat.is_some_and(|e| *e != l.own) {
            return Vec::new();
        }
        if let Some(why) = self.why_left_out(l, doc, line) {
            return vec![silent(why, true, LINE_SILENT_MS)];
        }
        if !sent {
            return Vec::new();
        }
        let Some(id) = l.ids.get(&line.uid).copied() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        match self.sends.line_who(id) {
            OnLine::Taken(a) => {
                let why = entry!(Error, Stream, "{} already sends to {}'s address, so {} is not sent: switch the other one off, and it starts by itself", a, name, name);
                return vec![shared(why, true, 0)];
            }
            OnLine::Standby(a) if doc.chain.computers.len() > 1 => {
                let backs = self.sends.line_backs(id);
                let why = backs.and_then(|b| backs_words(line, a, b));
                let loses = why.map(|why| Remark {
                    kind: AlertKind::LineLoses,
                    ..shared(why, false, 0)
                });
                return loses.into_iter().collect();
            }
            OnLine::Standby(a) => {
                let why = entry!(
                    Error,
                    Stream,
                    "{}. {} is not sent beside it, and starts here by itself once that one has stopped",
                    copy_words(a, line),
                    name
                );
                return vec![shared(why, false, LINE_SILENT_MS)];
            }
            OnLine::Intruder(a) => {
                let why = entry!(Error, Stream, "{} sends to {}'s address too. {} goes on, and what its receiver plays is not known: switch the other one off", a, name, name);
                out.push(shared(why, false, 0));
            }
            OnLine::Beside(a) if doc.chain.computers.len() == 1 => {
                out.push(shared(copy_words(a, line), false, LINE_BESIDE_MS));
            }
            OnLine::Beside(a) => {
                let why = entry!(
                    Error,
                    Stream,
                    "{} and this computer both send {}, and neither gives way: switch one off",
                    a,
                    name
                );
                out.push(shared(why, false, LINE_BESIDE_MS));
            }
            OnLine::Waits => return Vec::new(),
            OnLine::Ours => {}
        }
        // Seated elsewhere, and this one a backup of it.
        if l.placement
            .seats
            .get(&line.uid)
            .is_some_and(|e| *e != l.own)
        {
            return out;
        }
        match self.sends.line_why_not(id) {
            Some(LineWhy::AllOfThem(why)) => return vec![silent(why, true, LINE_SILENT_MS)],
            Some(LineWhy::It(why)) => {
                out.push(silent(why, false, LINE_SILENT_MS));
                return out;
            }
            None => {}
        }
        if let Some(how) = self.sends.line_leaves_late(id) {
            out.push(Remark {
                kind: AlertKind::LineLoses,
                ..shared(entry!(Error, Stream, "{}: {}", name, how), false, 0)
            });
        }
        let states = l.channels.get(&line.uid).into_iter().flatten();
        for (channel, state) in (1u16..).zip(states) {
            let Some(r) = line.route(channel) else {
                continue;
            };
            let Some(why) = self.why_silent(l, line, r, *state) else {
                let long = self.packets_too_long(l, r, line.delay_ms);
                let loses = self.sends.line_loses(id, channel);
                let loses =
                    loses.map(|w| entry!(Error, Stream, "{}: {}", line::name(&r.stream), w));
                out.extend(long.or(loses).map(|why| Remark {
                    channel,
                    kind: AlertKind::LineLoses,
                    all: false,
                    silent: false,
                    after_ms: 0,
                    why,
                }));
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
    fn why_left_out(&self, l: &Lines, doc: &Document, line: &Line) -> Option<Words> {
        let at = |s: &&SendStream| s.enabled && (s.group, s.port) == (line.group, line.port);
        if doc.shares_address(line) {
            return Some(entry!(
                Error,
                Stream,
                "another block has its address, {}",
                line.group
            ));
        }
        if let Some(s) = self.patch.sends.iter().find(at) {
            let name = line::name(&s.name);
            return Some(entry!(
                Error,
                Stream,
                "the send \"{}\" has its address",
                name
            ));
        }
        let most = self.patch.profile.blocks();
        // One that nobody is to send has no room here either, also where a block that is left out for
        // its address has a place.
        let full = l.sent.len() >= most || l.placement.silent.iter().any(|(b, _)| *b == line.uid);
        (full && !l.sent.contains(&line.uid)).then(|| {
            entry!(
                Error,
                Stream,
                "this engine sends {} Dante output blocks, the most: remove some",
                most
            )
        })
    }

    /// Whether the audio of route `r` of a line goes out, by the runner's word.
    fn goes(&self, l: &Lines, line: &Line, r: &Route) -> Goes {
        let ids = l.ids.get(&line.uid).zip(l.sources.get(&r.stream));
        ids.map_or(Goes::NoLine, |(id, source)| {
            let now = l.passed_ms.unwrap_or(l.since_ms);
            self.sends
                .line_goes(now, *id, r.channel, (source.id, r.from))
        })
    }

    /// Whether the packets of a source hold more audio than a line's delay leaves time for: their first
    /// sample is too old when they come. Known before any has come.
    fn packets_too_long(&self, l: &Lines, r: &Route, delay_ms: u16) -> Option<Words> {
        let sub = l.sources.get(&r.stream)?;
        let its = self.resolver_of(sub.id).described_by_sender(sub.id)?;
        let us = its.packet_time_us();
        let room = u64::from(delay_ms.saturating_sub(DANTE_AES67_LATENCY_MS)) * 1_000;
        let long = (us > room).then(|| {
            let ms = us as f64 / 1_000.0;
            entry!(
                Error,
                Stream,
                "{}: its packets are {} ms long",
                line::name(&r.stream),
                ms
            )
        })?;
        Some(match delay_ms <= 5 && us <= 8_000 {
            true => entry!(Error, Stream, "{}: choose 10 ms", long),
            false => entry!(
                Error,
                Stream,
                "{}, too long for a Dante output block: set it to 1 ms",
                long
            ),
        })
    }

    /// The rate of a source that is not a line's, 48 kHz.
    fn other_rate(&self, sub: Option<&SourceSub>, stream: &str) -> Option<u32> {
        let joined = sub.and_then(|s| self.resolver_of(s.id).joined(s.id));
        let its = joined.map(|(s, _)| s);
        let its = its.or_else(|| self.resolver.announced_as(stream).next())?;
        (its.sample_rate != 48_000).then_some(its.sample_rate)
    }

    /// Why the channel of a line that `r` is for is silent.
    fn why_silent(&self, l: &Lines, line: &Line, r: &Route, s: SourceState) -> Option<Words> {
        let (stream, from) = (r.stream.as_str(), r.from);
        let name = &line::name(stream);
        let sub = l.sources.get(stream);
        let state = sub.and_then(|s| self.resolver_of(s.id).state(s.id));
        let clock = sub.and_then(|s| l.clocks.get(&s.id));
        let failed = clock.and_then(|c| c.failed.as_ref());
        Some(match s {
            SourceState::Unknown | SourceState::None | SourceState::Sent => return None,
            SourceState::NoChannel => {
                entry!(Error, Stream, "{} has no channel {} now", name, from)
            }
            SourceState::OtherClock => self.other_clock(sub, stream),
            SourceState::NoClock => {
                let why = sub.and_then(|s| l.clocks.get(&s.id)).and_then(|c| c.why);
                let its = sub.and_then(|s| self.resolver_of(s.id).described_by_sender(s.id));
                let names = its.is_some_and(crate::resolve::names_ptp);
                match why.filter(|_| names) {
                    Some(StreamClockWhy::NoLock) => entry!(Error, Stream, "{}: this computer had no PTP lock when it began to receive it, and begins again", name),
                    Some(StreamClockWhy::NoisyLock) => entry!(Error, Stream, "{}: this computer's PTP lock was too unsteady when it began to receive it, and it begins again", name),
                    Some(StreamClockWhy::Other) => entry!(Error, Stream, "{} is not timed by PTP: it names a PTP clock and does not keep to it", name),
                    None => entry!(Error, Stream, "{} is not timed by PTP", name),
                }
            }
            SourceState::NotSent => match self.goes(l, line, r) {
                Goes::Not(why) => {
                    entry!(Error, Stream, "{} arrives, and is not sent: {}", name, why)
                }
                Goes::Out(_) | Goes::NoLine => return None,
            },
            SourceState::Loop => entry!(
                Error,
                Stream,
                "{} is a Dante output block itself: route what that block carries",
                name
            ),
            SourceState::Silent => match state {
                None => entry!(
                    Error,
                    Stream,
                    "{} is not received: the blocks carry {} different sources already, the most",
                    name,
                    self.patch.profile.line_sources()
                ),
                Some(st) => self.moved_words(l, stream).or_else(|| not_played(stream, st)).map(|w| right_one(w, st.taken.as_deref())).unwrap_or_else(|| match st.fine {
                    Fine::Conflict => entry!(Error, Stream, "two sources are named {}: route the right one again, or give one of them another name", name),
                    Fine::FormatMismatch => match self.other_rate(sub, stream) {
                        Some(rate) => entry!(Error, Stream, "{} is at {} Hz, and a Dante output block carries 48000 Hz only: set it to 48000 Hz", name, rate),
                        None => entry!(Error, Stream, "{}: its format cannot be sent on", name),
                    },
                    Fine::Held => entry!(Error, Stream, "{}: this engine has no room for its audio: use fewer channels of the blocks' sources", name),
                    _ if failed.is_some() => {
                        entry!(Error, Stream, "{} cannot be received: {}", name, failed)
                    }
                    _ if self.resolver.announced_as(stream).next().is_none() => {
                        entry!(
                            Error,
                            Stream,
                            "{} is not announced on the network, and nothing comes from it",
                            name
                        )
                    }
                    _ => entry!(Error, Stream, "{}: no audio arrives", name),
                }),
            },
        })
    }

    /// Whose clock a source names, and whose this engine follows.
    fn other_clock(&self, sub: Option<&SourceSub>, stream: &str) -> Words {
        use anyway_stream_proto::sdp::RefClock;
        let ours = self.line_clock();
        let who = |id: Option<[u8; 8]>| -> Words {
            id.map_or("no leader".into(), |id| {
                entry!(Info, Clock, "{}", line::id(identity_text(&id)))
            })
        };
        let name = line::name(stream);
        let its = sub.and_then(|s| self.resolver_of(s.id).described_by_sender(s.id));
        match its.map(|s| &s.ref_clock) {
            Some(RefClock::Ptp {
                grandmaster,
                domain,
            }) => entry!(
                Error,
                Clock,
                "Different clocks: {} names the PTP leader {} in domain {}, this computer follows {} in domain {}",
                name,
                who(Some(grandmaster.0)),
                domain,
                who(ours.leader),
                ours.domain
            ),
            _ => {
                let here = line::name(&self.patch.name);
                entry!(Error, Clock, "Different clocks: {}, {}", name, here)
            }
        }
    }

    /// Which of two devices of one name is sent on.
    fn of_two(&self, l: &Lines, stream: &str) -> Option<Words> {
        let id = l.sources.get(stream)?.id;
        let resolver = self.resolver_of(id);
        let two = resolver.state(id)?.flags.name_conflict;
        let its = resolver.described_by_sender(id).filter(|_| two)?;
        let at = its.origin;
        Some(entry!(
            Warn,
            Stream,
            "two devices are named {}: this is the one at {}",
            line::name(stream),
            at
        ))
    }

    /// What is in doubt of a source that is sent on: it may be another device.
    fn in_doubt(&self, l: &Lines, stream: &str) -> Option<Words> {
        let name = &line::name(stream);
        let id = l.sources.get(stream)?.id;
        let st = self.resolver_of(id).state(id)?;
        let shared = || {
            let other = st.shared.as_ref()?;
            Some(entry!(
                Warn,
                Stream,
                "{} is announced at the address {} comes from",
                line::name(other),
                name
            ))
        };
        let elsewhere = || {
            let (from, at) = st.elsewhere?;
            Some(entry!(
                Warn,
                Stream,
                "{} comes from {} as a new session: another device may have that address now. {}{}",
                name,
                from,
                crate::health::FOUND_AT,
                at
            ))
        };
        st.replaced
            .as_ref()
            .map(|w| entry!(Warn, Stream, "{}: {}", name, w))
            .or_else(elsewhere)
            .or_else(shared)
    }

    /// Who was heard sending to a line's address in one window of listening
    /// ([`SendAction::Listen`]). The engine's own packets may be among them: they are told by the
    /// address the engine was given ([`Core::set_own_address`]), which has to be the one the lines
    /// leave from. From another, they read as a second computer's. `sources`: while the line isn't sent
    /// by this engine, the channels, a bit each, that its own sources have audio for
    /// ([`Core::line_carries_of`]).
    pub fn line_heard(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        id: u32,
        heard: &[LineHeard],
        sources: u8,
    ) {
        let own = self.own_address;
        let watched = self.lines.iter_mut().flat_map(|l| l.watched.values_mut());
        if let Some(w) = watched.into_iter().find(|w| w.id == id) {
            let its = |h: &&LineHeard| h.heard.ssrc == w.ssrc && h.is_steady();
            let from = heard.iter().filter(its).map(|h| h.heard.from);
            let from = from.filter(|a| Some(*a) != own).min();
            let sent = from.is_some();
            (w.window_ms, w.from) = (Some(now_ms), from.or(w.from));
            w.heard |= sent;
            w.empty = if sent { 0 } else { w.empty.saturating_add(1) };
            return;
        }
        let ours: Vec<Ipv4Addr> = self.own_address.into_iter().collect();
        let acts = self.sends.line_heard(now_ms, id, &ours, heard, sources);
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
            c.comes = report.packet_age_ms.is_some_and(|ms| ms < NOT_CARRIED_MS);
            c.failed = report.failed.clone().map(Words::from);
        }
    }

    /// Whether the stream of this name, last described so and known by that unit, is a Dante output
    /// block, of whatever system: as its description says, else as its own host's announcement of it
    /// says (a=keywds, [`crate::resolve::Resolver::keywords_announced`]), else by its name alone
    /// ([`is_block`]). Another host's word does not make a source a block.
    fn is_block_stream(&self, name: &str, sdp: Option<&str>, unit: Option<&str>) -> bool {
        if let Some(said) = sdp.and_then(keywords_of) {
            return is_block(name, Some(&said));
        }
        let unit = || unit.and_then(Unit::parse)?.session;
        let Some(session) = session_of(sdp).or_else(unit) else {
            return is_block(name, None);
        };
        let mut announced = self.resolver.keywords_announced(name, session).peekable();
        match announced.peek() {
            None => is_block(name, None),
            Some(_) => announced.any(|k| is_block(name, Some(k))),
        }
    }

    /// The groups of the lines, sent or not: nothing else is to be sent there.
    pub(super) fn line_groups(&self) -> BTreeSet<Ipv4Addr> {
        let doc = self.lines.as_ref().and_then(|l| l.doc.as_ref());
        doc.iter()
            .flat_map(|d| d.lines.iter().map(|l| l.group))
            .collect()
    }

    /// The sessions of the lines, this system's and any other's that are announced: a stream of one of
    /// them is that line, whatever name a gateway gives it.
    fn line_sessions(&self) -> BTreeSet<Session> {
        let doc = self.lines.as_ref().and_then(|l| l.doc.as_ref());
        self.sessions_of(doc)
    }

    fn sessions_of(&self, doc: Option<&Document>) -> BTreeSet<Session> {
        // One that is routed is known by its own name, whoever says that it is a line.
        let known = |d: &Document| -> Vec<Session> {
            let its = d.streams();
            let its = its.iter().filter(|s| {
                let (unit, sdp) = d.known_of(s);
                !self.is_block_stream(s, sdp.as_deref(), unit.as_deref())
            });
            its.filter_map(|s| d.known_session(s)).collect()
        };
        let known = doc.map(known).unwrap_or_default();
        let mut all = self.resolver.line_sessions(&known);
        let own = doc.into_iter().flat_map(|d| &d.lines);
        all.extend(own.map(|l| (l.origin, l.session_id)));
        all
    }

    fn say_line(&mut self, unix_ms: u64, uid: Id, words: impl FnOnce(&Line) -> Words) {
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
            // Said at the start.
            l.store.take_words();
            let own = l.own;
            l.doc.iter_mut().for_each(|d| d.own_id = Some(own));
            self.notices.push(Notice::Lines);
        }
        self.learn_sources(&mut l, now_ms, unix_ms);
        self.place_blocks(&mut l, now_ms);
        let sent: Vec<Line> = self.lines_sent(&mut l, now_ms);
        self.watch_no_more(&mut l);
        self.follow_sends(&mut l, &sent, now_ms, unix_ms);
        self.give_places(&l, now_ms);
        self.watch(&mut l);
        self.follow_sources(&mut l, &sent, now_ms, unix_ms);
        self.learn_sources(&mut l, now_ms, unix_ms);
        self.follow_routes(&mut l, &sent, now_ms);
        self.follow_remarks(&mut l, now_ms);
        self.line_alerts(&mut l, unix_ms);
        self.save_learned(&mut l, now_ms);
        self.lines = Some(l);
        self.tell_who_sends(now_ms);
    }

    /// The blocks this engine sends or stands by for, as the placement has it: as many as it takes,
    /// those seated here first, since nobody else sends them, and backups in what is left; of each,
    /// those it has already, so that none that comes takes the place of one that is there; else in
    /// priority order. But a block that nobody has sent for a while comes before one that another engine
    /// sends: else every small node would stand by for the same few, and the rest stay silent.
    fn lines_sent(&self, l: &mut Lines, now_ms: u64) -> Vec<Line> {
        let was = std::mem::take(&mut l.sent);
        let Some(doc) = l.doc.as_ref().filter(|_| l.why_not().is_none()) else {
            return Vec::new();
        };
        // With none sent, none is left out for the number of them.
        let free = |line: &&Line| {
            Self::is_placed_here(l, line.uid) && self.why_left_out(l, doc, line).is_none()
        };
        let order = doc.block_order();
        let by_order = |line: &Line| order.iter().position(|b| *b == line.uid);
        let mut sent: Vec<Line> = doc.lines.iter().filter(free).cloned().collect();
        let on_air = self.on_air_of(&was, l);
        let long = |t: &u64| now_ms.saturating_sub(*t) >= LINE_WATCH_MS;
        let class = |line: &Line| match l.placement.seats.get(&line.uid) == Some(&l.own) {
            true => 0,
            _ if on_air.contains(&line.uid) => 1,
            _ if l.unsent.get(&line.uid).is_some_and(long) => 2,
            _ => 3,
        };
        sent.sort_by_key(|line| (class(line), !was.contains(&line.uid), by_order(line)));
        sent.truncate(self.patch.profile.blocks());
        l.sent = sent.iter().map(|line| line.uid).collect();
        sent
    }

    /// The lines whose sending this engine is to listen for: another computer's.
    fn to_watch(l: &Lines) -> &[Line] {
        let doc = l.doc.as_ref();
        let doc = doc.filter(|d| d.chain.rules == RULES && !d.is_carried_by(l.own));
        doc.map_or(&[], |d| &d.lines)
    }

    /// The lines that are not another computer's any more; before this engine sends them.
    fn watch_no_more(&mut self, l: &mut Lines) {
        let over: Vec<Id> = {
            let still = |uid: &Id| Self::to_watch(l).iter().any(|line| line.uid == *uid);
            l.watched
                .keys()
                .filter(|uid| !still(uid))
                .copied()
                .collect()
        };
        for w in over.iter().filter_map(|uid| l.watched.remove(uid)) {
            let (id, how) = (w.id, Listening::Seldom);
            self.send_actions
                .push(SendAction::Listen { id, at: None, how });
        }
    }

    /// Those that are; after this engine has stopped to send them.
    fn watch(&mut self, l: &mut Lines) {
        let mut new = Vec::new();
        for line in Self::to_watch(l) {
            if !l.watched.contains_key(&line.uid) {
                new.push((line.uid, line.ssrc(), (line.group, line.port)));
            }
        }
        for (uid, ssrc, at) in new {
            let (id, at, how) = (l.ids[&uid], Some(at), Listening::Seldom);
            self.send_actions.push(SendAction::Listen { id, at, how });
            let w = Watch {
                id,
                ssrc,
                window_ms: None,
                empty: 0,
                from: None,
                heard: false,
            };
            l.watched.insert(uid, w);
        }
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
        for line in sent {
            let id = l.ids[&line.uid];
            self.line_names.insert(id, line.name.clone());
            let acts = self.sends.upsert_line(now_ms, id, line);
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
            self.line_routes.remove(&id);
        }
        l.ids.retain(|uid, _| all.contains(uid));
    }

    /// One subscription for each stream that a channel of a line sent carries.
    fn follow_sources(&mut self, l: &mut Lines, sent: &[Line], now_ms: u64, unix_ms: u64) {
        let most = self.patch.profile.line_sources();
        // The blocks may ask for more than it takes. Those of the blocks seated here first, before
        // those it backs up; of each, those received already: none that comes takes the place of one
        // on the air.
        let mut wanted: BTreeSet<&str> = BTreeSet::new();
        let seated = |line: &&Line| l.placement.seats.get(&line.uid) == Some(&l.own);
        let (here, backed): (Vec<&Line>, Vec<&Line>) = sent.iter().partition(seated);
        for (lines, there) in [
            (&here, true),
            (&here, false),
            (&backed, true),
            (&backed, false),
        ] {
            for r in lines.iter().flat_map(|line| &line.routes) {
                let of_these = l.sources.contains_key(&r.stream) == there;
                let block = || self.is_block_stream(&r.stream, r.sdp.as_deref(), r.unit.as_deref());
                if of_these && wanted.len() < most && !block() {
                    wanted.insert(&r.stream);
                }
            }
        }
        // Silent since two have the name, and the unit that is known is announced by now: begun anew,
        // with its description.
        let told = |name: &str, s: &SourceSub| {
            let state = self.resolver_of(s.id).state(s.id);
            let conflict = state.is_some_and(|s| s.fine == Fine::Conflict);
            conflict && !s.described && self.unit_announced(l, name).is_some()
        };
        let all = l.sources.iter();
        let over = all.filter(|(n, s)| !wanted.contains(n.as_str()) || told(n, s));
        let over: Vec<String> = over.map(|(n, _)| n.clone()).collect();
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
            // Another computer's document names the unit alone: of two that have the name, that one.
            let sdp = sdp.or_else(|| self.unit_announced(l, name));
            let described = sdp.is_some();
            // One that a gateway announces goes by its description, as a person's own subscription does: by the
            // name it would be another one's that announces itself. Any other by the name, after a start
            // too, when nothing is announced yet: so it goes back to the unit it had.
            let there = session_of(sdp.as_deref());
            let there = there.is_some_and(|s| self.resolver.is_announced_by_another(name, s));
            let follow = match there {
                true => self.follow_of(name, sdp.as_deref()),
                false => Follow::Name,
            };
            // Written at once: after a power cut it is all that tells it from its namesake.
            let its = sdp.as_deref().filter(|_| follow == Follow::Sdp);
            let its = its.and_then(|sdp| unit_described(unit.as_deref(), sdp));
            if let Some((its, doc)) = its.as_ref().zip(l.doc.as_mut()) {
                if doc.learn_source(name, Some(its), None) {
                    (l.unsaved, l.saved_ms) = (true, None);
                }
            }
            let unit = its.or(unit);
            let sub = Subscription {
                id,
                label: String::new(),
                name: name.to_string(),
                identity: unit.clone(),
                enabled: true,
                follow: Some(follow),
                last_ptp: true,
                redundant_set: 0,
                delay_us: None,
                map: Vec::new(),
                paths: vec![PathEntry { endpoint: id, sdp }],
            };
            let source = SourceSub {
                id,
                unit,
                described,
                by_sdp: follow == Follow::Sdp,
            };
            l.sources.insert(name.to_string(), source);
            l.clocks.insert(id, SourceClock::default());
            self.line_sources.insert(id, name.to_string());
            if self.line_resolver.is_none() {
                self.line_resolver = Some(Box::new(self.resolver.for_lines()));
            }
            self.on_lines(now_ms, unix_ms, |r| r.upsert(now_ms, &sub));
        }
    }

    /// The description of a source as the unit the lines know it by announces it now.
    fn unit_announced(&self, l: &Lines, name: &str) -> Option<String> {
        let unit = l.doc.as_ref()?.known_of(name).0;
        let unit = unit.as_deref().and_then(Unit::parse)?;
        let its = self.resolver.announced_by_unit(name, &unit)?;
        Some(its.to_sdp())
    }

    /// A line's source is received no more.
    fn end_source(&mut self, now_ms: u64, unix_ms: u64, id: u32) {
        self.on_lines(now_ms, unix_ms, |r| r.remove(now_ms, id));
        for line in self.dropouts.remove(now_ms, unix_ms, id) {
            self.say(unix_ms, id, numbers(&line));
        }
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
    fn learn_sources(&mut self, l: &mut Lines, now_ms: u64, unix_ms: u64) {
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
                    if l.name_of(id).is_some() {
                        self.say(unix_ms, id, line);
                    }
                }
                Action::Changed { id, .. } => {
                    self.notices.push(Notice::Lines);
                    let fine = self.resolver_of(id).state(id).map(|s| s.fine);
                    let fine = fine.filter(|_| self.is_line_source(id));
                    for line in fine
                        .map(|f| self.dropouts.state(now_ms, unix_ms, id, f))
                        .unwrap_or_default()
                    {
                        self.say(unix_ms, id, numbers(&line));
                    }
                }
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
                        failed: c.failed.take(),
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
        // Once a pass for each: it goes through everything announced.
        let described: BTreeMap<u32, &anyway_stream_proto::sdp::StreamInfo> = l
            .sources
            .values()
            .filter_map(|s| Some((s.id, self.resolver_of(s.id).described_by_sender(s.id)?)))
            .collect();
        let sessions = match described.is_empty() {
            true => BTreeSet::new(),
            false => self.sessions_of(l.doc.as_ref()),
        };
        let several = l.doc.as_ref().is_some_and(|d| d.chain.computers.len() > 1);
        let (mut told, mut changed) = (Vec::new(), Vec::new());
        let (mut now, mut lacking) = (BTreeMap::new(), Vec::new());
        for line in sent {
            let mut states = Vec::new();
            let mut carries = Vec::new();
            for channel in 1..=line.channels {
                let of = line.route(channel).map(|r| {
                    if self.is_block_stream(&r.stream, r.sdp.as_deref(), r.unit.as_deref()) {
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
                    let its = id.and_then(|id| described.get(&id).copied());
                    if its.is_some_and(|s| sessions.contains(&(s.origin, s.session_id))) {
                        return (SourceState::Loop, None);
                    }
                    let received = Received {
                        fine: state.map_or(Fine::Missing, |s| s.fine),
                        stream: stream.filter(|_| !listens),
                        clock: its.map(|s| &s.ref_clock),
                        ptp: c.ptp,
                        comes: c.comes,
                        other_leader_ms: c
                            .other_since_ms
                            .filter(|_| {
                                let its = its.map(|s| (s.origin, s.session_id));
                                its.is_some() && its == c.named_ours
                            })
                            .map(|t| now_ms.saturating_sub(t)),
                    };
                    let (s, on) = source_state(&received, r.from, clock, &|a| groups.contains(&a));
                    let carried = id.filter(|_| on).map(|id| (id, r.from));
                    // Received is not sent: that it goes out, the runner says.
                    let goes = carried.filter(|_| s == SourceState::Sent);
                    let line = l.ids[&line.uid];
                    let goes = goes.map(|c| self.sends.line_goes(now_ms, line, channel, c));
                    let s = match goes {
                        None | Some(Goes::Out(_)) => s,
                        Some(Goes::Not(_)) => SourceState::NotSent,
                        Some(Goes::NoLine) => SourceState::Unknown,
                    };
                    (s, carried)
                });
                let (state, carried) = of.unwrap_or((SourceState::None, None));
                states.push(state);
                carries.push(carried);
            }
            let id = l.ids[&line.uid];
            let has = |s: &SourceState| matches!(s, SourceState::None | SourceState::Sent);
            // (Unknown: the line itself is not sent.)
            let lacks = states.iter().any(|s| !has(s) && *s != SourceState::Unknown);
            lacking.push((id, lacks && several));
            // Silent at first: that needs no telling.
            let was = self.line_routes.get(&id);
            let silent = was.is_none() && carries.iter().all(Option::is_none);
            if !silent && was != Some(&carries) {
                changed.push((id, carries.clone()));
                told.push(SendAction::Routes(LineRoutes {
                    line: id,
                    channels: carries,
                }));
            }
            now.insert(line.uid, states);
        }
        self.send_actions.append(&mut told);
        for (id, lacks) in lacking {
            self.sends.line_lacks(id, lacks);
        }
        self.line_routes.extend(changed);
        if now != l.channels {
            l.channels = now;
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
        let words = |all: &BTreeMap<(Id, u16), Standing>| -> Vec<((Id, u16), Words)> {
            let told = all.iter().filter(|(_, s)| s.over_ms == 0);
            told.map(|(key, s)| (*key, s.last.why.clone())).collect()
        };
        let before = words(&l.remarks);
        let mut was = std::mem::take(&mut l.remarks);
        // Another source has its own time to come.
        was.retain(|(uid, c), s| lines.iter().any(|l| l.uid == *uid) && route(*uid, *c) == s.of);
        for (key, last) in now {
            let before = was.remove(&key);
            // What it waited for has come: opening has its own time.
            let anew = |s: &Standing| last.why == OPENING && s.last.all && s.last.why != OPENING;
            let before = before.filter(|s| !anew(s));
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
        let mut now: BTreeMap<(AlertKind, u32), Vec<Words>> = BTreeMap::new();
        let mut all: BTreeMap<&str, (&Words, Vec<Words>)> = BTreeMap::new();
        let mut channels: BTreeMap<(AlertKind, u32), (Marked<String>, Vec<Words>)> =
            BTreeMap::new();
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
                (true, _) => {
                    let of = all.entry(why.as_str()).or_insert((why, Vec::new()));
                    of.1.push(named(line));
                }
                (_, 0) if s.last.kind != AlertKind::LineSilent => {
                    now.entry(key).or_default().push(why.clone())
                }
                (_, 0) => {
                    let text = entry!(Error, Stream, "{} is not sent: {}", named(line), why);
                    now.entry(key).or_default().push(text)
                }
                (_, c) => {
                    let of = channels
                        .entry(key)
                        .or_insert_with(|| (own(line), Vec::new()));
                    of.1.push(entry!(Error, Stream, "channel {}: {}", c, why));
                }
            }
        }
        for (key, (name, of)) in channels {
            let text = entry!(Error, Stream, "{}, {}", name, Words::joined(of));
            now.entry(key).or_default().push(text);
        }
        // What holds for all of them is one alert, not sixteen.
        let not_sent = all
            .into_values()
            .map(|(why, names)| entry!(Error, Stream, "{} not sent: {}", first_few(&names), why));
        let of_all: Vec<(AlertKind, Words)> = not_sent
            .map(|t| (AlertKind::LineSilent, t))
            .chain(self.lines_remarks(l))
            .collect();
        for (kind, text) in of_all {
            now.entry((kind, 0)).or_default().push(text);
        }
        let now: BTreeMap<(AlertKind, u32), Words> = now
            .into_iter()
            .map(|(key, all)| {
                let more = all.len().saturating_sub(NAMED);
                let text = Words::joined(all.into_iter().take(NAMED).collect());
                let rest = (more > 0).then(|| entry!(Info, Stream, "; {} more not listed", more));
                (key, text.followed_by(rest.unwrap_or("".into())))
            })
            .collect();
        let was = std::mem::take(&mut l.alerts);
        for key in was.keys().filter(|k| !now.contains_key(k)) {
            let (changes, moved) = self.health.hold_marked(key.0, key.1, unix_ms, None);
            self.take_held(unix_ms, changes, moved);
        }
        for (key, text) in now.iter().filter(|(k, t)| was.get(k) != Some(t)) {
            let text = Some(text.clone());
            let (changes, moved) = self.health.hold_marked(key.0, key.1, unix_ms, text);
            self.take_held(unix_ms, changes, moved);
        }
        self.tell_changes(l, &now, unix_ms);
        l.alerts = now;
    }

    /// An alert that stands and says something else by now, in the history, which has only what it said
    /// when it was raised: one line, and not again within [`TELL_AGAIN_MS`].
    fn tell_changes(
        &mut self,
        l: &mut Lines,
        now: &BTreeMap<(AlertKind, u32), Words>,
        unix_ms: u64,
    ) {
        l.told.retain(|key, _| now.contains_key(key));
        for (key, text) in now {
            let new = || (text.clone(), unix_ms);
            let told = l.told.entry(*key).or_insert_with(new);
            if told.0 != *text && unix_ms.abs_diff(told.1) >= TELL_AGAIN_MS {
                *told = new();
                self.say(unix_ms, 0, key.0.told_again(text.clone()));
            }
        }
    }

    /// What there is to say of the lines beside their sound: their receivers, their names, their
    /// sources' units, their file and the versions of them.
    fn lines_remarks(&self, l: &Lines) -> Vec<(AlertKind, Words)> {
        let mut out = Vec::new();
        let file = l.file.iter().map(|t| (AlertKind::LinesFile, t.clone()));
        out.extend(file);
        if let Some(why) = &l.save_failing {
            let text = entry!(Error, File, "which devices the Dante output blocks carry is not saved ({}): after a restart another one of the same name may be taken for one of them", why);
            out.push((AlertKind::LinesFile, text));
        }
        if !l.taken_away.is_empty() {
            let file = crate::dante::store::DANTE_FILE;
            let text = entry!(
                Error,
                File,
                "{}. To have the lines back as they were before, stop Anyway Route here and copy {}.before over {}. Any change of the lines here ends this alert",
                line::joined(&l.taken_away, "; "),
                file,
                file
            );
            out.push((AlertKind::LinesTakenAway, text));
        }
        let lost = l.overtaken.iter();
        out.extend(lost.map(|t| (AlertKind::LineVersions, t.clone())));
        let Some(doc) = l.doc.as_ref() else {
            return out;
        };
        for line in &doc.lines {
            let name = &own(line);
            if let Some(at) = self.name_elsewhere(doc, line) {
                let text = entry!(
                    Warn,
                    Discovery,
                    "Another system has a Dante output block named like {} too, at {}",
                    name,
                    at
                );
                out.push((AlertKind::LineNameTaken, text));
            }
            // Said once, of the later of the two.
            let earlier =
                |t: &&Line| t.uid != line.uid && name_key(&t.name) == name_key(&line.name);
            let mut before = doc.lines.iter().take_while(|t| t.uid != line.uid);
            if let Some(t) = before.find(earlier) {
                let text = entry!(
                    Warn,
                    Discovery,
                    "two blocks of this system are named like {}, at {} and {}: they were named on two engines that were apart. Rename one",
                    name,
                    t.group,
                    line.group
                );
                out.push((AlertKind::LineNameTaken, text));
            }
            // Where both chose the same there is nothing to settle.
            let kept = doc.kept_lines.iter();
            for kept in kept.filter(|k| k.uid == line.uid && !k.says_the_same(line)) {
                let mut said = vec![entry!(
                    Warn,
                    File,
                    "{} was changed on two engines while they were apart",
                    name
                )];
                for c in 1..=line.channels.max(kept.channels) {
                    let (its, other) = (carries(line, c), carries(kept, c));
                    if its != other {
                        said.push(entry!(
                            Warn,
                            File,
                            "channel {}: {}; the other version: {}",
                            c,
                            its,
                            other
                        ));
                    }
                }
                if said.len() == 1 {
                    said.push(
                        "The two carry the same, and differ in name, labels, home or delay".into(),
                    );
                }
                said.push(version_from(doc, kept.by, l.own));
                said.push("Route any channel of it again, as it should be, to settle it".into());
                let text = sentences(&said);
                out.push((AlertKind::LineVersions, text));
            }
        }
        let mut kept = doc.kept_chains.iter();
        if let Some(kept) = kept.find(|k| !k.says_the_same(&doc.chain)) {
            let other = kept.computers.first().map_or("", |c| c.name.as_str());
            let text = sentences(&[
                entry!(
                    Warn,
                    File,
                    "who carries the Dante output blocks was changed on two engines while they were apart. It is {}",
                    line::name(carrier(doc))
                ),
                entry!(Warn, File, "The other version: {}", line::name(other)),
                version_from(doc, kept.by, l.own),
                "Choose again".into(),
            ]);
            out.push((AlertKind::LineVersions, text));
        }
        let mut kept = doc.kept_orders.iter();
        if let Some(kept) = kept.find(|k| k.blocks != doc.order.blocks) {
            let text = sentences(&[
                "the order of blocks was changed on two computers while they were apart".into(),
                entry!(
                    Warn,
                    File,
                    "In use: {}",
                    order_words(doc, &doc.order.blocks)
                ),
                entry!(
                    Warn,
                    File,
                    "The other version: {}",
                    order_words(doc, &kept.blocks)
                ),
                version_from(doc, kept.by, l.own),
                "Choose again".into(),
            ]);
            out.push((AlertKind::LineVersions, text));
        }
        for name in l.sources.keys() {
            if let Some(why) = self.in_doubt(l, name) {
                let of = |line: &&Line| line.routes.iter().any(|r| r.stream == *name);
                let on = doc.lines.iter().filter(of);
                let on: Vec<Words> = on
                    .map(|line| entry!(Info, Stream, "{}", own(line)))
                    .collect();
                let text = entry!(Warn, Stream, "on {}, {}. If it is the right one, press {} at the block, in Dante out; if not, route the right one", first_few(&on), why, RIGHT_ONE);
                out.push((AlertKind::LineSource, text));
            }
        }
        out
    }

    /// Saves what was learned, at most once every [`REMEMBER_SAVE_MS`].
    fn save_learned(&mut self, l: &mut Lines, now_ms: u64) {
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
            Ok(()) => (l.unsaved, l.save_failing) = (false, None),
            // An alert says so.
            Err(e) => l.save_failing = Some(entry!(Error, File, "{}", line::other(e))),
        }
    }

    /// The engine stops: what was learned is saved.
    pub(super) fn lines_stopping(&mut self, now_ms: u64, unix_ms: u64) {
        if let Some(mut l) = self.lines.take() {
            self.learn_sources(&mut l, now_ms, unix_ms);
            l.saved_ms = None;
            self.save_learned(&mut l, 0);
            self.lines = Some(l);
        }
    }
}

/// Another block of the document named like this one ([`name_key`]), as two engines apart may name
/// them.
fn twin<'a>(doc: &'a Document, line: &Line) -> Option<&'a Line> {
    let key = name_key(&line.name);
    let like = |t: &&Line| t.uid != line.uid && name_key(&t.name) == key;
    doc.lines.iter().find(like)
}

/// Who made the version that waits. Of a computer without a name only the ID is known, which tells
/// nobody anything.
fn version_from(doc: &Document, id: Id, own: Id) -> Words {
    let its = doc.chain.computers.iter().find(|c| c.id == id);
    match its.filter(|c| !c.name.is_empty()) {
        Some(c) => entry!(
            Info,
            File,
            "The other version is from {}",
            line::name(c.name.clone())
        ),
        None if id == own => "The other version is from this computer".into(),
        None => "The other version is from another computer".into(),
    }
}

/// One after another, each whole.
fn sentences(all: &[Words]) -> Words {
    entry!(Warn, File, "{}", line::joined(all, ". "))
}

/// What was changed on this computer and is lost by the document `now` that came: it is too many
/// changes ahead to tell whether it knew of it.
fn overtaken(was: &Document, now: &Document, here: Id) -> Vec<Words> {
    let (lines, chain) = was.overtaken(here, now);
    let lines = lines.into_iter().filter_map(|uid| {
        let (a, b) = (was.line(uid)?, now.line(uid)?);
        let mut said = vec![entry!(
            Warn,
            File,
            "{} was changed here, and a document more than {} changes ahead came in its place",
            own(b),
            MAX_BEFORE
        )];
        for c in 1..=a.channels.max(b.channels) {
            let (was, now) = (carries(a, c), carries(b, c));
            if was != now {
                said.push(channel_now(b, c, now, was));
            }
        }
        said.push("Look whether that is right, and route any channel of it again".into());
        Some(sentences(&said))
    });
    let mut out: Vec<Words> = lines.collect();
    if was.order_overtaken(here, now) {
        out.push(sentences(&[
            entry!(
                Warn,
                File,
                "the order of blocks was changed here, and a document more than {} changes ahead came in its place",
                MAX_BEFORE
            ),
            entry!(Warn, File, "In use: {}", order_words(now, &now.order.blocks)),
            entry!(Warn, File, "The other version: {}", order_words(was, &was.order.blocks)),
            "Look whether that is right, and choose again".into(),
        ]));
    }
    if chain {
        out.push(entry!(
            Warn,
            File,
            "{} was to carry the Dante output blocks, as chosen here; a document more than {} changes ahead came, and it is {} now. Look whether that is right, and choose again",
            line::name(carrier(was)),
            MAX_BEFORE,
            line::name(carrier(now))
        ));
    }
    out
}

/// An order of blocks by their names, top first, those of `doc` alone.
fn order_words(doc: &Document, blocks: &[Id]) -> Words {
    let named = blocks.iter().filter_map(|uid| doc.line(*uid));
    let all: Vec<Words> = named.map(|l| entry!(Info, File, "{}", own(l))).collect();
    match all.is_empty() {
        true => "none named".into(),
        false => first_few(&all),
    }
}
