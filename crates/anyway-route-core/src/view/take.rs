// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The lock's three modes and the edits that wait for TAKE: Locked, a press looks; Edit, a press
//! plans, and nothing changes at any device until TAKE carries all out at once and locks again;
//! Direct, each press switches at once. The words are the core's; the screens draw them.
//!
//! An edit remembers what its output played when it was planned. When that is no longer so,
//! somebody else changed it: the edit leaves the count and says so, and is never carried out
//! until it is planned anew. The same when another device answers at an address it names, and when
//! the send's channel it is to play is not what it was (another input, another send). What a take
//! brings beyond its edits (the other outputs of a stopped subscription it starts) stands in the
//! list before it. The engines need nothing new for a take: [`take_plan`] makes all of one
//! engine's edits into the fewest of the calls every engine has.

use anyway_control_face::numbers::{limits, take_result};
use anyway_control_face::wire::{SourceKey, TakeAnswerEntry, TakeEntry, TakeLineEntry, FORMAT};

use super::blocks::is_block;
use super::lock::{cross, receive_words, Mode};
use super::matrix::{col_key, output_fault, BlockKind, Matrix, RowKind};
use super::sets::Change;
use super::trace::{input_step, rows_of, send_of, RowAt};
use super::{
    adaptation, display_name, engines, is_output, name_problem, new_subscription, ports_of,
    readable, routing, sort_with, subscriptions_of, to_output, Adaptation, Call, Device, OcaPortID,
    Plan, Routing, Sub, MAX_STREAM_CHANNEL,
};

/// After a TAKE the button takes no press for this long, so that a double press cannot unlock;
/// and after the count changed by another's doing, TAKE takes none.
pub const REST_MS: u64 = 800;
/// Direct, and Edit with nothing planned, end by themselves this long after the last press in the
/// matrix, and say so before.
pub const DIRECT_MS: u64 = 5 * 60_000;
pub const DIRECT_SAYS_MS: u64 = 30_000;
/// How long TAKE waits for a device, or a send, that is not there or not read (a link lost for a
/// moment) before its edits leave the count. Names of one edit that change a third time within it
/// hold TAKE no longer.
pub const LOST_MS: u64 = 10_000;
/// The page's beat ([`Take::beat`]) away for this long: the computer or the phone slept.
pub const SLEPT_MS: u64 = 5000;

/// A stream's channel that an output plays, and whether its subscription is on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plays {
    pub name: String,
    pub channel: u16,
    pub on: bool,
    /// Where the stream goes: which one of a name it is. "" when that cannot be told.
    pub destination: String,
}

/// The streams the devices know, and which one each subscription plays, as the matrix draws it.
pub(super) struct Known {
    ids: Vec<String>,
    of: Routing,
}

impl Known {
    pub(super) fn new(devices: &[Device]) -> Known {
        let list = engines(devices);
        Known {
            ids: list.iter().map(|d| d.id.clone()).collect(),
            of: routing(&list),
        }
    }

    /// Whether more than one stream has this name.
    pub(super) fn shared(&self, name: &str) -> bool {
        let named = |s: &&super::KnownStream| s.name == name && !s.missing;
        self.of.streams.iter().filter(named).count() > 1
    }

    /// `d`'s subscriptions, each with the destination of the stream it plays: not the one it
    /// was asked for, which another of its name may have taken over from.
    fn subs(&self, d: &Device) -> Vec<Sub> {
        let mut subs = subscriptions_of(d);
        if let Some(i) = self.ids.iter().position(|id| *id == d.id) {
            for s in &mut subs {
                let its = self.of.matched.get(&(i, s.id)).filter(|m| m.1 == 1);
                let to = its.and_then(|m| m.0.split_once('|'));
                s.destination = to.map_or(String::new(), |k| k.0.to_string());
            }
        }
        subs
    }

    /// The same as before, as far as is known: of two of one name, the same one.
    fn alike(&self, a: &[Plays], b: &[Plays]) -> bool {
        let same = |(a, b): (&Plays, &Plays)| {
            let (x, y) = (&a.destination, &b.destination);
            let one = x == y || x.is_empty() || y.is_empty() || !self.shared(&a.name);
            a.name == b.name && a.channel == b.channel && a.on == b.on && one
        };
        a.len() == b.len() && a.iter().zip(b).all(same)
    }
}

/// What `output` of `d` plays by its engine's subscriptions: more than one only while a change
/// is under way, or was cut short.
pub(super) fn plays(k: &Known, d: &Device, output: u16) -> Vec<Plays> {
    let mut out = Vec::new();
    if let Some((name, channel, destination)) = super::blocks::plays(d, output) {
        out.push(Plays {
            name,
            channel,
            on: true,
            destination,
        });
        return out;
    }
    for s in k.subs(d) {
        for (channel, p) in &s.map {
            if is_output(p) && p.index == output {
                out.push(Plays {
                    name: s.name.clone(),
                    channel: *channel,
                    on: s.on,
                    destination: s.destination.clone(),
                });
            }
        }
    }
    out
}

/// Another's doing, or one's own on another page or in a device's fields.
const SINCE: &str = " changed since";

/// What ends a field and an edit in what a reload keeps: taken out of the names.
const FIELD: char = '\u{6}';
const EDIT: char = '\u{7}';

/// What an output played before, of an edit.
fn previous(e: &Edit) -> String {
    let was = match e.was.is_empty() {
        true => "none",
        false => &e.was_words,
    };
    ["Previous: ", was].concat()
}

/// Its engine gave no answer: "No response from Wedges (192.0.2.44)".
fn no_response(e: &Edit) -> String {
    let host = super::address_host(&e.device);
    ["No response from ", &e.device_name, " (", host, ")"].concat()
}

/// One line of the list, under `heading` (a device, or how it went): `red` before `after`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListStep {
    pub heading: String,
    pub out: String,
    pub what: String,
    pub mark: &'static str,
    pub red: String,
    pub after: String,
    /// What it brings that nobody planned: "also starts: Out 2".
    pub also: String,
    /// What a press on its mark does ("" when nothing): the edit is dropped.
    pub cancel: String,
}

/// The list of what waits for TAKE, or of what became of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct List {
    pub title: String,
    pub sub: String,
    /// Those not taken, to be planned again.
    pub again: String,
    pub steps: Vec<ListStep>,
}

/// A stream's channel as an engine is asked for it: by the stream's name, and by its description
/// as well when another stream has that name ("" when none has).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Of {
    pub name: String,
    pub channel: u16,
    pub destination: String,
    pub sdp: String,
}

/// Channel `channel` of the stream `name` that goes to `destination`, as engine `d` is asked for
/// it. An engine finds a stream by its name: when another has that name (`shared`: some device
/// says so; or `d` hears one), it is given a description too, and plays the one at that address. It
/// must hear that one itself: else it would take another. (Later, when the one it plays goes,
/// another of its name takes over: a spare.)
pub(super) fn stream_of(
    d: &Device,
    name: &str,
    destination: &str,
    channel: u16,
    shared: bool,
) -> Result<Of, String> {
    let mut of = Of {
        name: name.to_string(),
        channel,
        ..Of::default()
    };
    let (mut heard, mut others) = (None, 0);
    for s in d.streams_seen.iter().filter(|s| s.name == name) {
        if s.destination == destination {
            heard = Some(s);
        } else {
            others += 1;
        }
    }
    // One alone is it, when nobody said where it goes.
    if !shared && others <= usize::from(destination.is_empty()) {
        return Ok(of);
    }
    let Some((s, (group, port))) = heard.zip(destination.rsplit_once(':')) else {
        return Err([
            "another send is called ",
            &display_name(name),
            ", and ",
            &d.name,
            " cannot tell them apart",
        ]
        .concat());
    };
    of.destination = destination.to_string();
    of.sdp = [
        "v=0\r\no=- 0 0 IN IP4 ",
        group,
        "\r\ns=",
        name,
        "\r\nc=IN IP4 ",
        group,
        "/32\r\nt=0 0\r\nm=audio ",
        port,
        " RTP/AVP 97\r\na=rtpmap:97 ",
        &format!("{}/{}/{}\r\n", s.encoding, s.sample_rate, s.channels),
    ]
    .concat();
    Ok(of)
}

/// Why nothing can be routed to `output` of `d`: its sound device failed with nothing routed to it,
/// and never opens then, as an engine tries only what is routed to. (Its name says why.)
fn unopened(d: &Device, output: u16) -> Option<String> {
    let g = d.output_group(output).filter(|g| g.state == 3)?;
    let of_it = |e: &(u16, OcaPortID)| {
        let of = d.output_group(e.1.index);
        is_output(&e.1) && of.is_some_and(|x| x.first == g.first)
    };
    let used = subscriptions_of(d).iter().any(|s| s.map.iter().any(of_it));
    (!used).then(|| output_fault(g))
}

/// One output of one engine, and what it is to play: a stream's channel, or nothing.
pub type Line = (u16, Option<Of>);

/// The outputs without a line that begin to play with one, and their names.
pub(super) type Also = (Vec<u16>, String);

/// The calls that make all of `lines` so on one engine: `route_plan`'s rules over all of them at
/// once, each subscription changed by one call. What an output is to play comes first, what it
/// played goes after.
pub fn take_plan(d: &Device, lines: &[Line]) -> Plan {
    planned(&Known::new(std::slice::from_ref(d)), d, lines).map(|p| p.0)
}

/// Whether a subscription left with no output is kept: one that nobody announces, added by its
/// description, which a person removes.
fn stays(d: &Device, s: &Sub) -> bool {
    super::by_description(&s.adaptation) && !d.hears(&s.name)
}

/// [`take_plan`]'s calls, and for each line the outputs without a line that begin to play with it
/// ("Out 2, Out 3").
pub(super) fn planned(
    k: &Known,
    d: &Device,
    lines: &[Line],
) -> Result<(Vec<Call>, Vec<Also>), String> {
    /// A subscription as the take leaves it.
    struct Left<'a> {
        sub: Option<&'a Sub>,
        name: &'a str,
        destination: &'a str,
        sdp: &'a str,
        map: Vec<(u16, OcaPortID)>,
        /// Its routes on outputs the card no longer has: the engine keeps them.
        kept: Vec<(u16, OcaPortID)>,
        grown: bool,
    }
    readable(d)?;
    // Those of Dante output blocks are each a call of its own, and bring nothing else.
    let mut on_lines = Vec::new();
    let mut others: Vec<Line> = Vec::new();
    for (output, to) in lines {
        if is_block(*output) {
            on_lines.extend(super::blocks::call(d, *output, to.as_ref())?);
        } else {
            others.push((*output, to.clone()));
        }
    }
    if others.len() < lines.len() {
        let (mut calls, also) = match others.is_empty() {
            true => (Vec::new(), Vec::new()),
            false => planned(k, d, &others)?,
        };
        let mut also = also.into_iter();
        let mut of = |output: u16| match is_block(output) {
            true => Also::default(),
            false => also.next().unwrap_or_default(),
        };
        let also = lines.iter().map(|x| of(x.0)).collect();
        calls.append(&mut on_lines);
        return Ok((calls, also));
    }
    let (outputs, _) = ports_of(d);
    let there = |i: u16| outputs.iter().any(|o| o.index == i);
    for (output, to) in lines {
        if !there(*output) {
            return Err("this engine has no such output".into());
        }
        if let Some(Of { name, channel, .. }) = to {
            if let Some(p) = name_problem(name) {
                return Err(p.to_string());
            }
            if !(1..=MAX_STREAM_CHANNEL).contains(channel) {
                return Err("no such channel".into());
            }
            if let Some(why) = unopened(d, *output) {
                return Err(why);
            }
        }
    }
    let subs = k.subs(d);
    let missing = |e: &(u16, OcaPortID)| is_output(&e.1) && !there(e.1.index);
    let mut left: Vec<Left> = Vec::new();
    for s in &subs {
        let (mut map, mut kept) = (Vec::new(), Vec::new());
        for e in &s.map {
            if missing(e) { &mut kept } else { &mut map }.push(e.clone());
        }
        left.push(Left {
            sub: Some(s),
            name: &s.name,
            destination: &s.destination,
            sdp: "",
            map,
            kept,
            grown: false,
        });
    }
    let mut into: Vec<Option<usize>> = Vec::new();
    for (output, to) in lines {
        // The subscription to that stream that has the output, else one turned on, else any.
        let mut target: Option<(u8, usize)> = None;
        for (i, l) in left.iter_mut().enumerate() {
            let had = l.map.len();
            l.map.retain(|e| !(is_output(&e.1) && e.1.index == *output));
            let its =
                |t: &Of| t.name == l.name && (t.sdp.is_empty() || t.destination == l.destination);
            if to.as_ref().is_some_and(its) {
                let on = l.sub.is_none_or(|s| s.on);
                let rank = if l.map.len() < had {
                    0
                } else {
                    2 - u8::from(on)
                };
                if target.is_none_or(|t| rank < t.0) {
                    target = Some((rank, i));
                }
            }
        }
        let Some(of) = to else {
            into.push(None);
            continue;
        };
        let i = target.map_or(left.len(), |t| t.1);
        into.push(Some(i));
        if i == left.len() {
            left.push(Left {
                sub: None,
                name: &of.name,
                destination: &of.destination,
                sdp: &of.sdp,
                map: Vec::new(),
                kept: Vec::new(),
                grown: true,
            });
        }
        left[i].map.push(to_output(of.channel, *output));
        left[i].grown = true;
    }
    let mut also = Vec::new();
    for i in into {
        let mut said = Also::default();
        let whole = i.map(|i| &left[i]);
        if let Some(l) = whole.filter(|l| l.sub.is_some_and(|s| !s.on)) {
            for o in &outputs {
                let in_it = |e: &(u16, OcaPortID)| is_output(&e.1) && e.1.index == o.index;
                if l.map.iter().any(in_it) && !lines.iter().any(|x| x.0 == o.index) {
                    if !said.0.is_empty() {
                        said.1.push_str(", ");
                    }
                    said.0.push(o.index);
                    said.1.push_str(&o.name);
                }
            }
        }
        also.push(said);
    }
    // Each new subscription gets a redundant set of its own.
    let mut set = 0;
    let mut free = || {
        let used = |n: u16| {
            d.endpoints
                .iter()
                .flatten()
                .any(|e| e.redundant_set_id == n)
        };
        set += 1;
        while used(set) {
            set += 1;
        }
        set
    };
    let (mut first, mut then) = (Vec::new(), Vec::new());
    for l in left {
        let Some(s) = l.sub else {
            if !l.map.is_empty() {
                let mut endpoint = new_subscription(l.name, l.map, free());
                if !l.sdp.is_empty() {
                    endpoint.adaptation_data = adaptation::write(&Adaptation {
                        name: l.name.to_string(),
                        identity: None,
                        sdp: Some(l.sdp.to_string()),
                    });
                }
                first.push(Call::Add { endpoint });
            }
            continue;
        };
        let calls = if l.grown { &mut first } else { &mut then };
        let alike =
            l.map.len() + l.kept.len() == s.map.len() && l.map.iter().all(|e| s.map.contains(e));
        if !alike {
            calls.push(if l.map.is_empty() && l.kept.is_empty() && !stays(d, s) {
                Call::Delete { id: s.id }
            } else {
                Call::SetMap {
                    id: s.id,
                    map: l.map,
                    kept: l.kept,
                }
            });
        }
        if l.grown && !s.on {
            calls.push(Call::Start { id: s.id });
        }
    }
    first.append(&mut then);
    Ok((first, also))
}

/// How an edit stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Fit {
    Holds,
    #[default]
    /// Its device or its send is not there, or not read, for the moment.
    Waits,
    /// Its device or its send is gone.
    Gone,
    /// Its output no longer plays what it played when this was planned, its send's channel is
    /// another, or another device answers.
    Changed,
    /// Done elsewhere already: nothing is left to take.
    Done,
}

/// Which device answers at an address: its device ID, or its name when it gives none (its address
/// is the edit's own). An instance number, once engines give one, belongs in here.
fn who(d: &Device) -> String {
    match d.info.as_ref().filter(|i| i.aid != [0; 16]) {
        Some(i) => crate::ident::hex(&i.aid),
        None => ["\u{1}", d.name.as_str()].concat(),
    }
}

/// The same of what `output` is of: a Dante output block's, the line too, as its number may be
/// another's later.
fn who_at(d: &Device, output: u16) -> String {
    match super::blocks::block_at(d, output) {
        Some((l, _)) => [&who(d), LINE, &crate::ident::hex(&l.uid)].concat(),
        None => who(d),
    }
}

/// The device's part of it.
fn device_of(who: &str) -> &str {
    who.split_once(LINE).map_or(who, |x| x.0)
}

/// A device that was told by its ID before and now: when both are known, it is another for certain.
/// Where either is told by name and address only, it is not certain.
fn changed<T>(name: &str, was: &str, now: &str) -> Result<T, Not> {
    if was.starts_with('\u{1}') || now.starts_with('\u{1}') {
        let words = [
            "It is not certain that this is still ",
            name,
            ". Press again to change it",
        ];
        return Err((Fit::Changed, words.concat()));
    }
    not(Fit::Changed, name, " is another device now")
}

/// What stands between a device and its line in [`who_at`].
const LINE: &str = "\u{2}";

/// Why an edit does not stand.
type Not = (Fit, String);

/// "Console" and " is not reachable".
#[inline(never)]
fn not<T>(f: Fit, name: &str, words: &str) -> Result<T, Not> {
    Err((f, [name, words].concat()))
}

/// The device at `id`, called `name`, when it is there and read.
fn read<'a>(devices: &'a [Device], id: &str, name: &str) -> Result<&'a Device, Not> {
    match asked(devices, id) {
        Some(d) => Ok(d),
        None if find(devices, id).is_some_and(|d| d.reachable) => {
            not(Fit::Gone, name, " is being read")
        }
        None => not(Fit::Gone, name, " is not reachable"),
    }
}

/// One planned change: what `output` of `device` is to play, or nothing (`on` false).
#[derive(Clone, Debug, Default)]
struct Edit {
    device: String,
    who: String,
    output: u16,
    /// The row pressed: what is to come on, or what is to go off; under the device that sends it.
    row: RowAt,
    on: bool,
    was: Vec<Plays>,
    /// How its engine is asked for the stream that is to come on.
    of: Of,
    /// Of an engine's send that is to come on: which engine, the send, and the input that its
    /// channel carries.
    from_who: String,
    send: (u32, u16),
    fit: Fit,
    lost_at: Option<u64>,
    /// The outputs without an edit that begin to play with it: their names, and which they are.
    also: String,
    also_on: Vec<u16>,
    /// Its words as of the last check that found it so: kept for when the device or the send is
    /// no longer there to be asked.
    device_name: String,
    out: String,
    from: String,
    short: String,
    was_words: String,
    /// Why it waits, or is out: "Stagebox B Out 1 changed since".
    why: String,
    /// What to know of it: it was planned on another device than the one it is on now.
    note: String,
    /// Its fault was there when the list was opened.
    seen: bool,
    /// What the list last said of it, when that changed, and how often in a row.
    told: String,
    told_on: Vec<u16>,
    told_at: u64,
    told_times: u32,
}

impl Edit {
    /// It as all is now, or why it does not stand: `first`, whatever it was. With no `rows` (in
    /// an engine's turn, when there is no matrix) a stream of no engine is not looked for.
    fn now(
        &self,
        k: &Known,
        devices: &[Device],
        rows: Option<&[RowAt]>,
        first: bool,
    ) -> Result<Edit, Not> {
        const NOT_FOUND: &str = " not found";
        let mut e = self.clone();
        let d = read(devices, &self.device, &self.device_name)?;
        e.who = who_at(d, self.output);
        if !first && device_of(&e.who) != device_of(&self.who) {
            return changed(&self.device_name, device_of(&self.who), device_of(&e.who));
        }
        if super::blocks::port(d, self.output).is_none() {
            return not(Fit::Gone, &self.receive(), NOT_FOUND);
        }
        // Another line has its number.
        if !first && e.who != self.who {
            return not(Fit::Changed, &self.receive(), " was removed");
        }
        // Said here, of this line alone: `planned` refuses all of a device's.
        if let Some(why) = unopened(d, self.output).filter(|_| self.on) {
            return not(Fit::Gone, &d.name, &[": ", &why].concat());
        }
        let row = rows.and_then(|l| l.iter().find(|r| r.key == self.row.key));
        if self.on && self.row.kind == RowKind::Engine {
            let from = read(devices, &self.row.device, &self.row.device_name)?;
            e.from_who = who(from);
            if !first && e.from_who != self.from_who {
                return changed(&self.row.device_name, &self.from_who, &e.from_who);
            }
            let at = usize::from(self.row.channel).wrapping_sub(1);
            let send = send_of(devices, &self.row);
            match send.and_then(|(_, s)| Some((s.id, *s.inputs.get(at)?))) {
                Some(s) if first || s == self.send => e.send = s,
                _ => return not(Fit::Changed, &self.short, SINCE),
            }
        } else if self.on && rows.is_some() {
            match row {
                None => return not(Fit::Gone, &self.short, NOT_FOUND),
                Some(r) if r.device != self.row.device => {
                    return not(Fit::Changed, &self.short, SINCE);
                }
                _ => {}
            }
        }
        match row {
            Some(r) => e.row.clone_from(r),
            None => e.row.shared |= k.shared(&self.row.name),
        }
        if self.on {
            let r = &e.row;
            match stream_of(d, &r.name, &r.destination, r.channel, r.shared) {
                Ok(of) => e.of = of,
                Err(why) => return Err((Fit::Gone, why)),
            }
            e.row.shared |= !e.of.sdp.is_empty();
        }
        e.was = plays(k, d, self.output);
        if !first && !k.alike(&e.was, &self.was) {
            let f = match e.is(&e.was) {
                true => Fit::Done,
                false => Fit::Changed,
            };
            return not(f, &self.receive(), SINCE);
        }
        let to = receive_words(devices, &self.device, self.output);
        // (A Dante output block's is the Dante device's name, without the computer's.)
        let out = to.strip_prefix(&d.name).filter(|_| !is_block(self.output));
        e.out = out.unwrap_or(&to).trim_start().to_string();
        e.device_name.clone_from(&d.name);
        e.was_words = plays_words(rows.unwrap_or_default(), devices, &e.was);
        (e.from, e.short) = row_words(devices, &e.row);
        e.fit = Fit::Holds;
        e.lost_at = None;
        e.why.clear();
        e.seen = false;
        Ok(e)
    }

    /// Every text a reload keeps, in its order.
    #[inline(never)]
    fn texts(&mut self) -> [&mut String; 16] {
        [
            &mut self.device,
            &mut self.who,
            &mut self.row.key,
            &mut self.row.name,
            &mut self.row.destination,
            &mut self.row.device,
            &mut self.row.device_name,
            &mut self.from_who,
            &mut self.device_name,
            &mut self.out,
            &mut self.from,
            &mut self.short,
            &mut self.was_words,
            &mut self.why,
            &mut self.also,
            &mut self.note,
        ]
    }

    /// Whether the list says another thing of it now than at the last check, and TAKE waits for
    /// whoever reads it.
    fn told_anew(&mut self, now: u64) -> bool {
        let words = [
            &self.device_name,
            &self.out,
            &self.from,
            &self.was_words,
            &self.also,
        ];
        let told = words.map(String::as_str).join("\n");
        let was = std::mem::replace(&mut self.told, told);
        // What begins to play with it is no name: each change of that is waited for.
        let on = self.told_on != self.also_on;
        self.told_on.clone_from(&self.also_on);
        if was.is_empty() || was == self.told && !on {
            return false;
        }
        if on {
            return true;
        }
        if now >= self.told_at + LOST_MS {
            self.told_times = 0;
        }
        self.told_at = now;
        self.told_times += 1;
        self.told_times < 3
    }

    /// Planned anew after `was`: said when that was on another device.
    fn moved_from(&mut self, was: &Edit) {
        if self.who != was.who || self.from_who != was.from_who {
            self.note = " · another device than before".into();
        }
    }

    fn line(&self) -> Line {
        (self.output, self.on.then(|| self.of.clone()))
    }

    /// Whether `now` is what this edit asks for.
    fn is(&self, now: &[Plays]) -> bool {
        match now {
            [] => !self.on,
            [p] => {
                let r = &self.row;
                let its = !r.shared || p.destination == r.destination;
                self.on && p.on && p.name == r.name && p.channel == r.channel && its
            }
            _ => false,
        }
    }

    /// It is not counted: changed since, or its device or send is gone.
    fn out_of_it(&self) -> bool {
        matches!(self.fit, Fit::Changed | Fit::Gone)
    }

    fn col(&self) -> String {
        col_key(&self.device, self.output)
    }

    fn receive(&self) -> String {
        match is_block(self.output) {
            true => self.out.clone(),
            false => [&self.device_name, " ", &self.out].concat(),
        }
    }

    /// "Keys R → Console Out 2", "Main R → Laptop Out 2 · off".
    fn said(&self) -> String {
        let off = if self.on { "" } else { " · off" };
        [&self.short, " → ", &self.receive(), off].concat()
    }
}

/// What a draw needs of the lock ([`Take::state`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    pub mode: Mode,
    /// The button's word.
    pub word: String,
    /// Edits wait: the button is TAKE, and CANCEL is there.
    pub planned: bool,
    /// TAKE takes no press.
    pub off: bool,
    /// What is wrong, to be said in red before anything else.
    pub bad: String,
    /// What is said when nothing else is.
    pub quiet: String,
    /// Locked, with nothing at all to say, and something here can be edited: how to begin.
    pub hint: &'static str,
    /// Part of the last take was not taken: the list says which.
    pub failed: bool,
    /// What the last check found done already, by another's doing: said once.
    pub done: String,
    /// Each marked crossing: its row, its column, the mark's kind and its words.
    pub marks: Vec<[String; 4]>,
}

/// One edit of a take: whether it is so now, or why not.
#[derive(Clone, Debug)]
struct Taken {
    edit: Edit,
    /// Its device has answered, or not ("": it did not say why).
    answered: bool,
    error: String,
    /// It gave no answer in time: what was last read of it may not be so any more.
    silent: bool,
    taken: bool,
    /// Of a take before the last one, whose failure nobody has seen yet.
    old: bool,
    /// What its output plays now, in words; none while its device cannot be asked.
    now: Option<(Vec<Plays>, String)>,
}

/// The lock of a device's own page (feature `phone`). There is nothing to take there, and nothing
/// that switches: a name is saved when it is done. So it is Locked or Edit, never Direct or TAKE;
/// those are the matrix's, which finds its own lock as it left it, whatever was pressed here. It
/// opens as the matrix is: from Edit or Direct one can write at once.
#[cfg(feature = "phone")]
#[derive(Clone, Copy, Debug)]
pub struct Fields {
    open: bool,
    /// The last press or letter typed.
    pressed_at: u64,
}

#[cfg(feature = "phone")]
impl Fields {
    /// The page is opened from a matrix in `mode`.
    pub fn of(mode: Mode, now: u64) -> Fields {
        Fields {
            open: mode.editable(),
            pressed_at: now,
        }
    }

    /// Whether the fields can be written in.
    pub fn open(&self) -> bool {
        self.open
    }

    /// The button's word.
    pub fn word(&self) -> &'static str {
        match self.open {
            true => "Edit",
            false => "Locked",
        }
    }

    /// What is said when a field is touched that cannot be written in for the lock alone: the line
    /// that the matrix's page says on its own; "" while it is open.
    pub fn hint(&self) -> &'static str {
        match self.open {
            true => "",
            false => crate::words::screen::PAGE_PRESS_LOCKED,
        }
    }

    /// The button pressed: it said `said` as it went down.
    pub fn press(&mut self, said: &str, now: u64) {
        if said == self.word() {
            self.open = !self.open;
        }
        self.pressed_at = now;
    }

    /// A letter typed.
    pub fn pressed(&mut self, now: u64) {
        self.pressed_at = now;
    }

    /// Every second or so: five minutes with no press lock it. Whether they did.
    pub fn beat(&mut self, now: u64) -> bool {
        let ends = self.open && now.saturating_sub(self.pressed_at) >= DIRECT_MS;
        self.open &= !ends;
        ends
    }
}

/// The lock of one screen: its mode, the edits that wait, and how the last take went.
#[derive(Clone, Debug)]
pub struct Take {
    mode: Mode,
    edits: Vec<Edit>,
    /// The button takes no press before this.
    rest_until: u64,
    /// When the list last changed by another's doing, so that TAKE rests.
    count_at: Option<u64>,
    /// The last press in the matrix, or when the last edit went.
    pressed_at: u64,
    /// The last beat, by the page's clock and by the wall's.
    beat_at: Option<(u64, u64)>,
    /// The fault said is seen: the list was opened.
    seen: bool,
    last: Vec<Taken>,
    ended: Option<String>,
    /// See [`Take::undo`].
    undo: Vec<(String, [u8; 16])>,
    done: String,
    /// Whether any device takes edits, as of the last check.
    editable: bool,
    /// See [`Take::set_ears`].
    #[cfg(feature = "phone")]
    ears: usize,
}

impl Default for Take {
    fn default() -> Take {
        Take {
            mode: Mode::Locked,
            edits: Vec::new(),
            rest_until: 0,
            count_at: None,
            pressed_at: 0,
            beat_at: None,
            seen: false,
            last: Vec::new(),
            ended: None,
            undo: Vec::new(),
            done: String::new(),
            editable: false,
            #[cfg(feature = "phone")]
            ears: 0,
        }
    }
}

/// A send's channel in words, whole ("Stage 1-8 · 1 Kick") and short ("Kick"); after its device's
/// name when another send has the same one.
pub(super) fn row_words(devices: &[Device], r: &RowAt) -> (String, String) {
    let send = display_name(&r.name);
    let n = r.channel;
    let mut long = format!("{send} · {n}");
    let mut short = format!("{send} {n}");
    if let Some(s) = input_step(devices, r) {
        long.push(' ');
        long.push_str(&s.label);
        // An input nobody named says nothing by itself.
        if s.label != format!("In {}", s.index) {
            short = s.label;
        }
    }
    if r.shared {
        long = [&r.device_name, " · ", &long].concat();
        short = [&r.device_name, " ", &short].concat();
    }
    (long, short)
}

/// What `now` is in words: "off", or the sends' channels.
fn plays_words(rows: &[RowAt], devices: &[Device], now: &[Plays]) -> String {
    if now.is_empty() {
        return "off".to_string();
    }
    let mut out = String::new();
    for p in now {
        if !out.is_empty() {
            out.push_str(", ");
        }
        let row = rows.iter().find(|r| {
            let its = !r.shared || r.destination == p.destination;
            r.name == p.name && r.channel == p.channel && its
        });
        out.push_str(&match row {
            Some(r) => row_words(devices, r).0,
            None => format!("{} · {}", display_name(&p.name), p.channel),
        });
    }
    out
}

fn find<'a>(devices: &'a [Device], id: &str) -> Option<&'a Device> {
    devices.iter().find(|d| d.id == id)
}

/// A device that can be asked what it plays, and which one it is.
fn asked<'a>(devices: &'a [Device], id: &str) -> Option<&'a Device> {
    find(devices, id).filter(|d| {
        let told = d.info.is_some() || d.unsupported.iter().any(|u| u == "deviceInfo");
        d.reachable && told && d.ports.is_some() && readable(d).is_ok()
    })
}

/// What became of an Undo, from each engine's answer (none: it has no such method) or why it gave
/// none.
pub fn undone_words(made: &[Result<Option<TakeAnswerEntry>, String>]) -> String {
    let answers = || made.iter().flatten().flatten();
    let count = |f: fn(u8) -> bool| {
        let all = answers().flat_map(|a| &a.results);
        all.filter(|r| f(r.result)).count()
    };
    let head = match answers().any(|a| a.applied) {
        true => "Undone",
        false => "Not undone",
    };
    let mut out = vec![head.to_string()];
    let since = count(|r| r == take_result::CHANGED_SINCE);
    let not = count(|r| r > take_result::CHANGED_SINCE);
    for (n, words) in [(since, "changed since"), (not, "not available")] {
        if n > 0 {
            out.push(format!("{n} {words}"));
        }
    }
    out.extend(made.iter().filter_map(|m| m.as_ref().err().cloned()));
    out.join(" · ")
}

/// The row of what is played; one made up for a stream that is no row any more.
pub(super) fn played_row(rows: &[RowAt], p: &Plays) -> RowAt {
    let its = |r: &&RowAt| {
        let one = !r.shared || r.destination == p.destination;
        r.name == p.name && r.channel == p.channel && one
    };
    let none = || RowAt {
        key: super::matrix::row_key(&p.name, &p.destination, p.channel),
        name: p.name.clone(),
        destination: p.destination.clone(),
        channel: p.channel,
        missing: true,
        ..RowAt::default()
    };
    rows.iter().find(its).cloned().unwrap_or_else(none)
}

/// How one output stands against what a set has for it.
pub(super) struct Stands {
    /// It plays that already.
    pub is: bool,
    pub device: String,
    pub output: String,
    pub to: String,
    pub now: String,
}

/// `c` as an edit, as all is now; or why it cannot be made.
fn edit_of(k: &Known, rows: &[RowAt], devices: &[Device], c: &Change) -> Result<Edit, String> {
    let d = find(devices, &c.device);
    let mut e = Edit {
        device_name: d.map_or(String::new(), |d| d.name.clone()),
        device: c.device.clone(),
        output: c.output,
        on: c.to.is_some(),
        ..Edit::default()
    };
    if let Some(to) = &c.to {
        e.row.clone_from(to);
    } else if let Some(p) = d.and_then(|d| plays(k, d, c.output).into_iter().next()) {
        // The row that goes off: the one it plays.
        e.row = played_row(rows, &p);
    }
    e.now(k, devices, Some(rows), true).map_err(|(_, why)| why)
}

pub(super) fn stands(
    k: &Known,
    rows: &[RowAt],
    devices: &[Device],
    c: &Change,
) -> Result<Stands, String> {
    let e = edit_of(k, rows, devices, c)?;
    Ok(Stands {
        is: e.is(&e.was),
        to: if e.on { e.from.clone() } else { "off".into() },
        output: e.out,
        device: e.device_name,
        now: e.was_words,
    })
}

/// What each counted edit brings beside itself, by its device's edits together.
fn bring(k: &Known, edits: &mut [Edit], devices: &[Device]) {
    for d in devices {
        let of = |e: &Edit| e.fit == Fit::Holds && e.device == d.id;
        let mut lines = Vec::new();
        for e in edits.iter().filter(|e| of(e)) {
            lines.push(e.line());
        }
        if lines.is_empty() {
            continue;
        }
        let mut also = planned(k, d, &lines)
            .map_or(Vec::new(), |p| p.1)
            .into_iter();
        for e in edits.iter_mut().filter(|e| of(e)) {
            (e.also_on, e.also) = also.next().unwrap_or_default();
        }
    }
}

impl Take {
    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// The edits TAKE would carry out, those it waits for among them.
    pub fn count(&self) -> usize {
        self.counted().len() + self.ears()
    }

    /// How many of the phone's own ears wait for this TAKE too (feature `phone`): the app keeps
    /// what is planned for them, and carries it out.
    #[cfg(feature = "phone")]
    pub fn set_ears(&mut self, n: usize) {
        self.ears = n;
        // Those a restart kept, too.
        if n > 0 {
            self.mode = Mode::Edit;
        }
    }

    fn ears(&self) -> usize {
        #[cfg(feature = "phone")]
        return self.ears;
        #[cfg(not(feature = "phone"))]
        0
    }

    /// How many are planned, those TAKE would leave out and the ears among them.
    pub fn waiting(&self) -> usize {
        self.edits.len() + self.ears()
    }

    /// Whether nothing at all is planned.
    fn nothing(&self) -> bool {
        self.waiting() == 0
    }

    /// Which outputs those are of.
    fn counted(&self) -> Vec<(String, u16)> {
        let mut out = Vec::new();
        for e in &self.edits {
            if matches!(e.fit, Fit::Holds | Fit::Waits) {
                out.push((e.device.clone(), e.output));
            }
        }
        sort_with(&mut out, Ord::cmp);
        out
    }

    /// The button's word.
    pub fn word(&self) -> String {
        match self.mode {
            Mode::Locked => "Locked".into(),
            Mode::Direct => "Direct".into(),
            Mode::Edit if self.nothing() => "Edit".into(),
            Mode::Edit => format!("Take {}", self.count()),
        }
    }

    /// Why TAKE takes no press now; "" when it does.
    fn why_not(&self, now: u64, live: bool) -> String {
        // An ear may hear a stream that no device of ours sends.
        if !live && !self.edits.is_empty() {
            return "Not connected: TAKE waits".into();
        }
        if let Some(e) = self.edits.iter().find(|e| e.fit == Fit::Waits) {
            // A plan a reload kept waits until its devices are read.
            return if e.why.is_empty() {
                [&e.device_name, " is being read"].concat()
            } else {
                e.why.clone()
            };
        }
        if self.count() == 0 {
            return self.edits.first().map_or(String::new(), |e| e.why.clone());
        }
        // One take at a time: the one before has not been answered yet.
        if let Some(t) = self.last.iter().find(|t| !t.answered) {
            return ["The last TAKE waits for ", &t.edit.device_name].concat();
        }
        if self.count_at.is_some_and(|at| now < at + REST_MS) {
            return "The list has just changed".into();
        }
        String::new()
    }

    /// Unlocked with nothing planned: it does not stay so by itself.
    fn idle(&self) -> bool {
        self.mode != Mode::Locked && self.nothing()
    }

    /// Every second or so, and before any press is heard: `now` by the page's clock, which may
    /// stand while the computer sleeps, and `wall`, which does not. After a sleep, or five minutes
    /// with no press, what is unlocked with nothing planned is locked. Whether it was.
    pub fn beat(&mut self, now: u64, wall: u64) -> bool {
        let was = self.beat_at.replace((now, wall));
        let slept =
            was.is_some_and(|(n, w)| now.saturating_sub(n).max(wall.saturating_sub(w)) >= SLEPT_MS);
        let ends = self.idle() && (slept || now.saturating_sub(self.pressed_at) >= DIRECT_MS);
        if ends {
            self.mode = Mode::Locked;
        }
        ends
    }

    /// Every edit against what the devices say now. `live`: the page's own link.
    pub fn check(&mut self, m: &Matrix, devices: &[Device], now: u64, live: bool) {
        self.done.clear();
        self.editable = live && devices.iter().any(can_edit);
        if self.edits.is_empty() && self.last.is_empty() {
            return;
        }
        if !self.edits.is_empty() {
            self.pressed_at = now;
        }
        let rows = rows_of(m);
        let k = Known::new(devices);
        let before = self.counted();
        if live {
            self.edits.retain_mut(|e| {
                fit(&k, e, &rows, devices, now);
                if e.fit != Fit::Done {
                    return true;
                }
                if !self.done.is_empty() {
                    self.done.push_str(", ");
                }
                self.done.push_str(&e.said());
                self.done.push_str(" · already done elsewhere");
                false
            });
            // Read by name: kept in that order when one is renamed.
            for e in std::mem::take(&mut self.edits) {
                self.put(e);
            }
            bring(&k, &mut self.edits, devices);
        }
        // Another's doing: the count, or anything that the list says. A name that comes and goes
        // does not hold TAKE for good: it takes by the devices, not by their names.
        let mut held = self.counted() != before;
        for e in &mut self.edits {
            held |= e.told_anew(now);
        }
        if held {
            self.count_at = Some(now);
        }
        for t in &mut self.last {
            let there = asked(devices, &t.edit.device);
            let Some(d) = there.filter(|d| who_at(d, t.edit.output) == t.edit.who) else {
                // Read again when it is back.
                t.now = None;
                t.silent = false;
                continue;
            };
            if t.answered && !t.taken {
                let p = plays(&k, d, t.edit.output);
                t.taken = t.edit.is(&p);
                let words = plays_words(&rows, devices, &p);
                t.now = (!t.silent).then_some((p, words));
            }
        }
    }

    /// A press in the matrix in Direct, or a change the page makes (a device's field, the Dante
    /// lines' delay): its time.
    pub fn pressed(&mut self, now: u64) {
        self.pressed_at = now;
    }

    /// A press on the button that said `said` when it went down, at `down`. Whether it is a TAKE:
    /// [`Take::devices`] and [`Take::plan`] then say what to call.
    pub fn press(&mut self, said: &str, down: u64, now: u64, live: bool) -> bool {
        if down < self.rest_until || said != self.word() {
            return false;
        }
        match self.mode {
            Mode::Locked => {
                self.mode = Mode::Edit;
                self.pressed_at = now;
                self.forget();
            }
            Mode::Edit if !self.nothing() => {
                if !self.why_not(down, live).is_empty() {
                    return false;
                }
                self.mode = Mode::Locked;
                self.rest_until = now + REST_MS;
                #[cfg(feature = "phone")]
                {
                    self.ears = 0;
                    // The ears alone: no device is asked anything, and the last take stays told.
                    if self.edits.is_empty() {
                        return true;
                    }
                }
                // What failed before and nobody has seen stays in the list, but for the outputs
                // of this take.
                self.forget();
                let edits = &self.edits;
                self.last
                    .retain(|t| !t.taken && !edits.iter().any(|e| e.col() == t.edit.col()));
                for t in &mut self.last {
                    t.old = true;
                }
                for edit in std::mem::take(&mut self.edits) {
                    self.last.push(Taken {
                        answered: edit.out_of_it(),
                        error: edit.why.clone(),
                        edit,
                        silent: false,
                        taken: false,
                        old: false,
                        now: None,
                    });
                }
                self.ended = None;
                self.undo.clear();
                return true;
            }
            _ => self.mode = Mode::Locked,
        }
        false
    }

    /// The last take's result goes, once it is over: something else begins. Not a failure that
    /// nobody has seen.
    fn forget(&mut self) {
        if self.ended.is_some() && (self.seen || !self.failed()) {
            self.last.clear();
            self.ended = None;
        }
    }

    /// The button held for 0.6 s, pressed at `down`: Direct, or why not.
    pub fn hold(&mut self, down: u64, now: u64) -> String {
        if down < self.rest_until {
            return String::new();
        }
        if !self.nothing() {
            let n = self.waiting();
            return format!("{n} wait: TAKE or CANCEL first");
        }
        self.mode = match self.mode {
            Mode::Direct => Mode::Locked,
            _ => Mode::Direct,
        };
        self.forget();
        self.pressed_at = now;
        String::new()
    }

    /// The screen went off or the page was left: Direct ends.
    pub fn away(&mut self) {
        if self.mode == Mode::Direct {
            self.mode = Mode::Locked;
        }
    }

    /// CANCEL: every edit dropped, and locked.
    pub fn cancel(&mut self) -> String {
        let n = self.waiting();
        self.edits.clear();
        #[cfg(feature = "phone")]
        self.set_ears(0);
        self.mode = Mode::Locked;
        format!("{n} cancelled")
    }

    /// The list is open: what was wrong is seen.
    pub fn opened(&mut self) {
        self.seen = true;
        for e in &mut self.edits {
            e.seen = !e.why.is_empty();
        }
    }

    /// The `n`th edit of the list, dropped.
    pub fn drop_edit(&mut self, n: usize) -> String {
        if n >= self.edits.len() {
            return String::new();
        }
        [&self.edits.remove(n).said(), " · dropped"].concat()
    }

    /// A press on the crossing of `row` and `col` in Edit: planned, dropped or, when it had
    /// changed since, planned anew. What it did, in words.
    pub fn edit(&mut self, m: &Matrix, devices: &[Device], row: &str, col: &str) -> String {
        let rows = rows_of(m);
        let (Some(c), Some(r)) = (
            cross(m, devices, row, col),
            rows.iter().find(|r| r.key == row),
        ) else {
            return "no such crossing".into();
        };
        if self.mode != Mode::Edit {
            return String::new();
        }
        let at = self.edits.iter().position(|e| e.col() == col);
        let anew =
            at.is_some_and(|i| self.edits[i].fit == Fit::Changed && self.edits[i].row.key == row);
        if let Some(i) = at.filter(|&i| !anew && (self.edits[i].row.key == row || c.on)) {
            return self.drop_edit(i);
        }
        let mut e = Edit::default();
        let d = find(devices, &c.device);
        e.device_name = d.map_or(String::new(), |d| d.name.clone());
        e.device = c.device;
        e.output = c.output;
        e.on = !c.on;
        e.row.clone_from(r);
        let k = Known::new(devices);
        let mut edit = match e.now(&k, devices, Some(&rows), true) {
            Ok(e) => e,
            Err((_, why)) => return why,
        };
        if let Some(i) = at.filter(|_| anew) {
            edit.moved_from(&self.edits[i]);
        }
        if let Some(why) = d.and_then(|d| planned(&k, d, &[edit.line()]).err()) {
            return [&edit.said(), ": ", &why].concat();
        }
        if let Some(i) = at {
            self.edits.remove(i);
        }
        let mut said = edit.said() + &edit.note;
        let at = self.put(edit);
        bring(&k, &mut self.edits, devices);
        let also = &self.edits[at].also;
        if !also.is_empty() {
            said = [&said, " · also starts: ", also].concat();
        }
        said
    }

    /// What is planned, for a set to be made of it.
    pub fn planned(&self) -> Vec<Change> {
        let of = |e: &Edit| Change {
            device: e.device.clone(),
            output: e.output,
            to: e.on.then(|| e.row.clone()),
        };
        let stands = self.edits.iter().filter(|e| !e.out_of_it());
        stands.map(of).collect()
    }

    /// A set recalled ([`super::sets::compare`]'s changes): each planned as if pressed, in the
    /// place of what was planned for its output. How many are, and why the others are not. Only
    /// in Edit.
    pub fn recall(
        &mut self,
        m: &Matrix,
        devices: &[Device],
        changes: &[Change],
    ) -> (usize, Vec<String>) {
        if self.mode != Mode::Edit {
            return (0, Vec::new());
        }
        let rows = rows_of(m);
        let k = Known::new(devices);
        let (mut n, mut not) = (0, Vec::new());
        for c in changes {
            let edit = edit_of(&k, &rows, devices, c).and_then(|e| {
                let d = find(devices, &e.device).ok_or("not reachable")?;
                match planned(&k, d, &[e.line()]) {
                    Ok(_) => Ok(e),
                    Err(why) => Err([&e.said(), ": ", &why].concat()),
                }
            });
            match edit {
                Ok(e) => {
                    self.edits.retain(|x| x.col() != e.col());
                    if !e.is(&e.was) {
                        self.put(e);
                        n += 1;
                    }
                }
                Err(why) => not.push(why),
            }
        }
        bring(&k, &mut self.edits, devices);
        (n, not)
    }

    /// Kept in the list's order: by device, then by output. Its place there.
    fn put(&mut self, e: Edit) -> usize {
        let at = self.edits.partition_point(|x| {
            let by = x.device_name.cmp(&e.device_name);
            by.then_with(|| x.device.cmp(&e.device))
                .then_with(|| x.output.cmp(&e.output))
                .is_lt()
        });
        self.edits.insert(at, e);
        at
    }

    /// What was not taken, planned again from what plays now: TAKE n. What to know of it: the first
    /// that is on another device than before.
    pub fn again(&mut self, m: &Matrix, devices: &[Device]) -> String {
        let mut said = String::new();
        let rows = rows_of(m);
        let k = Known::new(devices);
        for t in std::mem::take(&mut self.last) {
            if t.taken {
                continue;
            }
            let e = match t.edit.now(&k, devices, Some(&rows), true) {
                Ok(mut e) => {
                    e.moved_from(&t.edit);
                    if said.is_empty() && !e.note.is_empty() {
                        said = e.said() + &e.note;
                    }
                    e
                }
                // Not to be read now: as it was planned, and judged when it can be.
                Err(_) => {
                    let mut e = t.edit;
                    e.fit = Fit::Waits;
                    e.lost_at = None;
                    e.why.clear();
                    e
                }
            };
            if !self.edits.iter().any(|x| x.col() == e.col()) {
                self.put(e);
            }
        }
        self.ended = None;
        bring(&k, &mut self.edits, devices);
        self.mode = Mode::Edit;
        said
    }

    /// The devices of the take under way; or, for one of them (`to`, else ""), those whose sends it
    /// brings to it, which [`Take::plan`] asks again.
    pub fn devices(&self, to: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for t in self.last.iter().filter(|t| !t.answered) {
            let e = &t.edit;
            let id = if to.is_empty() {
                &e.device
            } else if e.device == to && !e.from_who.is_empty() {
                &e.row.device
            } else {
                continue;
            };
            if !out.contains(id) {
                out.push(id.clone());
            }
        }
        out
    }

    /// The calls of the take under way on device `id`, as it and those that send to it are at this
    /// moment (`devices`): a line that is not as the list said it at the press is not carried out.
    pub fn plan(&mut self, devices: &[Device], id: &str) -> Plan {
        let d = find(devices, id).ok_or("not reachable")?;
        readable(d)?;
        let k = Known::new(devices);
        let of = |t: &Taken| t.edit.device == id && !t.answered;
        for t in self.last.iter_mut().filter(|t| of(t)) {
            match t.edit.now(&k, devices, None, false) {
                // Asked for as it is now: another of its name may have come since the press.
                Ok(is) => (t.edit.of, t.edit.row.shared) = (is.of, is.row.shared),
                Err((_, why)) => {
                    t.answered = true;
                    t.error = why;
                }
            }
        }
        // Left out, a line may change what another brings: until all bring what they said.
        loop {
            let mut lines = Vec::new();
            for t in self.last.iter().filter(|t| of(t)) {
                lines.push(t.edit.line());
            }
            let (calls, also) = planned(&k, d, &lines)?;
            let mut on = self.last.iter_mut().filter(|t| of(t)).zip(&also);
            let Some((t, _)) = on.find(|(t, also)| t.edit.also_on != also.0) else {
                return Ok(calls);
            };
            t.answered = true;
            t.error = [&t.edit.receive(), SINCE].concat();
        }
    }

    /// The take under way on device `id` as one call (AnywayRoutes Take): all of it or nothing, and
    /// the engine keeps what undoes it. `None`: with [`Take::plan`]'s calls, as a Dante output is
    /// among them, or two streams are played by one output. `number`: the same for every engine of
    /// this take.
    pub fn one_call(
        &mut self,
        m: &Matrix,
        devices: &[Device],
        id: &str,
        number: [u8; 8],
    ) -> Result<Option<TakeEntry>, String> {
        // What does not stand any more leaves it here, and so does what cannot be made.
        self.plan(devices, id)?;
        let of = |t: &&Taken| t.edit.device == id && !t.answered;
        let edits: Vec<&Edit> = self.last.iter().filter(of).map(|t| &t.edit).collect();
        let odd = |e: &&Edit| is_block(e.output) || e.was.iter().filter(|p| p.on).count() > 1;
        if edits.is_empty() || edits.len() > limits::TAKE_LINES || edits.iter().any(odd) {
            return Ok(None);
        }
        let rows = rows_of(m);
        let key = |row: &RowAt| super::sets::send_entry(devices, &rows, row).channel(row.channel);
        let mut lines = Vec::with_capacity(edits.len());
        for e in edits {
            let was = e.was.iter().find(|p| p.on);
            lines.push(TakeLineEntry {
                output: e.output,
                to: if e.on {
                    key(&e.row)
                } else {
                    SourceKey::default()
                },
                asked: true,
                expects: was.map_or_else(SourceKey::default, |p| key(&played_row(&rows, p))),
            });
        }
        Ok(Some(TakeEntry {
            format: FORMAT,
            number,
            lines,
            ..TakeEntry::default()
        }))
    }

    /// Engine `id`'s answer to [`Take::one_call`]: what stopped it is said at its own line.
    pub fn answered_all(&mut self, id: &str, a: &TakeAnswerEntry, clock: &str) {
        if a.undo != [0; 16] {
            self.undo.push((id.to_string(), a.undo));
        }
        if !a.applied {
            for t in &mut self.last {
                if t.edit.device != id || t.answered {
                    continue;
                }
                let its = a.results.iter().find(|r| r.output == t.edit.output);
                let (receive, short) = (t.edit.receive(), &t.edit.short);
                let why = match its.map_or(take_result::NOT_DONE, |r| r.result) {
                    take_result::CHANGED_SINCE => [&receive, SINCE].concat(),
                    take_result::NO_SUCH_OUTPUT => [&receive, " not found"].concat(),
                    take_result::SOURCE_NOT_HEARD => {
                        [short, " is not received by ", &t.edit.device_name].concat()
                    }
                    take_result::NO_ROOM => [&t.edit.device_name, " has no room for it"].concat(),
                    _ => continue,
                };
                t.answered = true;
                t.error = why;
            }
        }
        let why = match a.applied {
            true => "",
            false => "another change on this device failed",
        };
        self.answered(id, why, clock);
    }

    /// What undoes the last take: each engine that made its part, and the ID it is asked for by.
    /// Of what was answered, not of what was asked. Nothing while a take is under way.
    pub fn undo(&self) -> &[(String, [u8; 16])] {
        match self.ended {
            Some(_) => &self.undo,
            None => &[],
        }
    }

    /// The Undo is asked for: it is offered no more, and the last take's result goes.
    pub fn undoing(&mut self) -> Vec<(String, [u8; 16])> {
        if self.ended.is_none() {
            return Vec::new();
        }
        self.last.clear();
        self.ended = None;
        std::mem::take(&mut self.undo)
    }

    /// Engine `id` has answered the take, or `error` says why not. `clock`: the time now, as the
    /// screen says it.
    pub fn answered(&mut self, id: &str, error: &str, clock: &str) {
        for t in &mut self.last {
            if t.edit.device == id && !t.answered {
                t.answered = true;
                t.silent = error.starts_with("no answer");
                t.error = if t.silent {
                    no_response(&t.edit)
                } else {
                    error.to_string()
                };
            }
        }
        if self.last.iter().all(|t| t.answered) {
            self.ended = Some(clock.to_string());
            self.seen = false;
        }
    }

    /// The take is over and part of it was not taken.
    fn failed(&self) -> bool {
        self.ended.is_some() && self.last.iter().any(|t| !t.taken)
    }

    /// "4 taken", "3 of 4 taken"; nothing while it is under way.
    fn result(&self) -> String {
        if self.ended.is_none() {
            return String::new();
        }
        let of = |old: bool| self.last.iter().filter(move |t| t.old == old);
        let all = of(false).count();
        let n = of(false).filter(|t| t.taken).count();
        let before = of(true).filter(|t| !t.taken).count();
        let mut out = if n == all {
            format!("{all} taken")
        } else {
            format!("{n} of {all} taken")
        };
        if before > 0 {
            out = format!("{out}, {before} not before");
        }
        out
    }

    /// What a draw needs: the button, the line under the tabs, and each crossing's mark.
    pub fn state(&self, m: &Matrix, now: u64, live: bool) -> State {
        let planned = self.mode == Mode::Edit && !self.nothing();
        let why_not = if planned {
            self.why_not(now, live)
        } else {
            String::new()
        };
        let failed = self.failed();
        let mut result = self.result();
        if let Some(clock) = &self.ended {
            result.push(' ');
            result.push_str(clock);
        }
        let fault = self.edits.iter().find(|e| e.out_of_it() && !e.seen);
        // A grey TAKE says why, whatever else there is; then what nobody has seen yet.
        let resting = self.count_at.is_some_and(|at| now < at + REST_MS);
        let bad = match fault {
            Some(e) if why_not.is_empty() || resting => e.why.clone(),
            _ if !why_not.is_empty() => why_not.clone(),
            // In Direct what a press did is said, not what is over.
            _ if failed && self.mode != Mode::Direct && !(planned && self.seen) => result.clone(),
            _ => String::new(),
        };
        let quiet = match self.mode {
            Mode::Locked => result,
            _ if self.idle()
                && now.saturating_sub(self.pressed_at) + DIRECT_SAYS_MS >= DIRECT_MS =>
            {
                "Locks in 30 s".into()
            }
            Mode::Edit => "Edits wait for TAKE".into(),
            Mode::Direct => "Each press switches at once".into(),
        };
        let begins = self.mode == Mode::Locked && quiet.is_empty() && self.editable;
        State {
            mode: self.mode,
            hint: if begins {
                crate::words::screen::PAGE_PRESS_LOCKED
            } else {
                ""
            },
            word: self.word(),
            planned,
            off: !why_not.is_empty(),
            bad,
            quiet,
            failed,
            done: self.done.clone(),
            marks: self.marks(m),
        }
    }

    fn marks(&self, m: &Matrix) -> Vec<[String; 4]> {
        let mut out = Vec::new();
        let mut mark = |row: &str, col: &str, kind: &str, words: &str| {
            out.push([row, col, kind, words].map(String::from));
        };
        let under_way = self.last.iter().filter(|t| !t.answered).map(|t| &t.edit);
        for e in self.edits.iter().chain(under_way) {
            let col = e.col();
            if e.out_of_it() {
                mark(&e.row.key, &col, "refused", &e.why);
                continue;
            }
            for (row, on) in &m.routes {
                if on.contains_key(&col) && !(e.on && *row == e.row.key) {
                    mark(row, &col, "going", "planned off");
                }
            }
            if e.on {
                mark(&e.row.key, &col, "coming", "planned on");
            }
        }
        out
    }

    /// The list: what waits, by device, then how the last take went.
    pub fn list(&self) -> List {
        let mut l = List::default();
        for e in &self.edits {
            let mark = match (e.out_of_it(), e.on) {
                (true, _) => "refused",
                (_, true) => "coming",
                _ => "going",
            };
            let after = match e.out_of_it() {
                true => String::new(),
                _ => previous(e) + &e.note,
            };
            // One that waits says why, as one that is out does.
            let after = if e.why.is_empty() {
                after
            } else {
                String::new()
            };
            l.steps.push(ListStep {
                heading: e.device_name.clone(),
                out: e.out.clone(),
                what: if e.on { e.from.clone() } else { "off".into() },
                mark,
                red: e.why.clone(),
                after,
                also: also_line("also starts: ", e),
                cancel: ["Drop: ", &e.said()].concat(),
            });
        }
        if self.nothing() {
            l.title = self.result();
        } else {
            l.title = format!("{} planned", self.count());
            l.sub = "Nothing changes until TAKE.".into();
        }
        if self.ended.is_none() {
            return l;
        }
        for taken in [false, true] {
            let n = self.last.iter().filter(|t| t.taken == taken).count();
            if !taken && n > 0 {
                l.again = "Plan again".to_string();
                if l.sub.is_empty() {
                    l.sub = format!("{n} of {} changes failed", self.last.len());
                }
            }
            for t in self.last.iter().filter(|t| t.taken == taken) {
                let e = &t.edit;
                let (mark, red, after) = if taken {
                    let mark = if e.on { "playing" } else { "none" };
                    (mark, String::new(), previous(e))
                } else {
                    let why = if t.error.is_empty() {
                        "not done"
                    } else {
                        &t.error
                    };
                    // What it is to play: whether that is heard is not known here.
                    let after = match &t.now {
                        Some((_, w)) => ["Current: ", w].concat(),
                        None => "Current route not confirmed.".to_string(),
                    };
                    ("refused", why.to_string(), after)
                };
                l.steps.push(ListStep {
                    heading: if taken {
                        format!("Taken {n}")
                    } else {
                        "Not taken".into()
                    },
                    out: e.out.clone(),
                    what: if e.on {
                        [&e.device_name, " ← ", &e.from].concat()
                    } else {
                        [&e.device_name, " · off"].concat()
                    },
                    mark,
                    red,
                    after,
                    also: if taken {
                        also_line("also started: ", e)
                    } else {
                        String::new()
                    },
                    cancel: String::new(),
                });
            }
        }
        l
    }

    /// The edits as a reload of the page keeps them; a take under way, whose answers the reload
    /// loses: what became of it is read from the devices; and one that failed in part, until that
    /// is seen, after the time it ended.
    pub fn saved(&self) -> String {
        let mut out = String::new();
        let unseen = self.failed() && !self.seen;
        if let Some(clock) = self.ended.as_ref().filter(|_| unseen) {
            out.push_str(clock);
            out.push(EDIT);
        }
        let mut one = |e: &Edit, taking: u32| {
            let mut put = |t: &str| {
                out.extend(t.chars().filter(|c| ![FIELD, EDIT].contains(c)));
                out.push(FIELD);
            };
            for t in e.clone().texts() {
                put(t);
            }
            for n in [
                e.send.0,
                e.send.1.into(),
                e.output.into(),
                e.row.channel.into(),
                e.on.into(),
                (e.fit == Fit::Changed).into(),
                taking,
            ] {
                put(&n.to_string());
            }
            for p in &e.was {
                put(&p.name);
                put(&p.channel.to_string());
                // "1", or "1 239.1.2.3:5004": a plan kept before that said where it goes loads too.
                put(&[if p.on { "1 " } else { "0 " }, &p.destination].concat());
            }
            out.push(EDIT);
        };
        for e in &self.edits {
            one(e, 0);
        }
        // All of a take that is not over: what is done of it counts too.
        if self.ended.is_none() || unseen {
            for t in &self.last {
                let mut e = t.edit.clone();
                e.why.clone_from(&t.error);
                let how = if t.taken { 3 } else { 1 + u32::from(t.old) };
                one(&e, how);
            }
        }
        out
    }

    /// The lock as a page opens: locked, or the edits a reload kept.
    pub fn restored(saved: &str, clock: &str) -> Take {
        let mut t = Take::default();
        let mut clock = clock;
        for one in saved.split(EDIT) {
            let f: Vec<&str> = one.split(FIELD).collect();
            if f.len() == 1 && !one.is_empty() {
                clock = one;
            }
            // Its fields, three for each channel played, and what follows the last mark: "".
            if f.len() < 24 || !f.len().is_multiple_of(3) {
                continue;
            }
            let mut e = Edit::default();
            for (to, t) in e.texts().into_iter().zip(&f) {
                to.push_str(t);
            }
            let num = |i: usize| f[i].parse::<u32>().unwrap_or(0);
            for i in (23..f.len() - 1).step_by(3) {
                e.was.push(Plays {
                    name: f[i].to_string(),
                    channel: num(i + 1) as u16,
                    on: f[i + 2].starts_with('1'),
                    destination: f[i + 2].get(2..).unwrap_or_default().to_string(),
                });
            }
            if !e.from_who.is_empty() {
                e.row.kind = RowKind::Engine;
            }
            e.send = (num(16), num(17) as u16);
            e.output = num(18) as u16;
            e.row.channel = num(19) as u16;
            e.on = num(20) == 1;
            if num(21) == 1 {
                e.fit = Fit::Changed;
            }
            if num(22) > 0 {
                t.ended = Some(clock.to_string());
                t.last.push(Taken {
                    error: std::mem::take(&mut e.why),
                    old: num(22) == 2,
                    edit: e,
                    answered: true,
                    silent: false,
                    taken: num(22) == 3,
                    now: None,
                });
            } else {
                t.mode = Mode::Edit;
                t.put(e);
            }
        }
        t
    }
}

/// "also starts: Out 2", or nothing.
fn also_line(words: &str, e: &Edit) -> String {
    if e.also.is_empty() {
        return String::new();
    }
    [words, &e.also].concat()
}

/// How `e` stands against what the devices say now; its words anew while it holds.
fn fit(k: &Known, e: &mut Edit, rows: &[RowAt], devices: &[Device], now: u64) {
    match e.now(k, devices, Some(rows), false) {
        Err((Fit::Done, _)) => e.fit = Fit::Done,
        // Until it is planned anew, whatever is so now.
        _ if e.fit == Fit::Changed => {}
        Ok(is) => *e = is,
        Err((mut f, why)) => {
            if f == Fit::Gone && now.saturating_sub(*e.lost_at.get_or_insert(now)) < LOST_MS {
                f = Fit::Waits;
            }
            // A new fault, or one more that leaves the count: not seen yet.
            if f != e.fit || why != e.why {
                e.seen = false;
            }
            e.fit = f;
            e.why = why;
            e.also.clear();
            e.also_on.clear();
        }
    }
}

/// Whether an edit of `d` is taken at all: it answers, its patch is not pinned, no other controller
/// has it locked, and this one may do more than look. (That it is being read again is for a moment.)
fn can_edit(d: &Device) -> bool {
    let access = d.access.is_none_or(|a| !a.locked && a.role >= 2);
    d.reachable && d.endpoints.is_some() && !super::pinned(d) && access
}

/// What each device is called over its columns in the phone's short header: `names` with the
/// width each has (px), measured by `px`. The first that fits, and that no other device could be
/// read as: the whole name; its first words; cut at the end; later words; cut in the middle. A
/// device with one output: its initials.
pub fn short_names(names: &[(String, f64)], px: &dyn Fn(char) -> f64) -> Vec<String> {
    let wide = |t: &str| t.chars().map(px).sum::<f64>();
    let low: Vec<String> = names.iter().map(|n| n.0.to_lowercase()).collect();
    let one = |i: usize| -> String {
        let (name, room) = (&names[i].0, names[i].1);
        let others = || {
            low.iter()
                .enumerate()
                .filter(move |(k, _)| *k != i)
                .map(|(_, m)| m)
        };
        let fits = |t: &str| wide(t) <= room;
        let words: Vec<&str> = name.split_whitespace().collect();
        let has = |t: &str| {
            let t = format!(" {} ", t.to_lowercase());
            others().any(|m| format!(" {m} ").contains(&t))
        };
        // As much of `t` as fits before `end`.
        let cut = |t: &str, end: &str| {
            let mut t = t.trim_end().to_string();
            while !t.is_empty() && !fits(&format!("{t}{end}")) {
                t.pop();
                t.truncate(t.trim_end().len());
            }
            t
        };
        if fits(name) {
            return name.clone();
        }
        if room < 36.0 {
            let first: String = words.iter().filter_map(|w| w.chars().next()).collect();
            return if words.len() > 1 {
                cut(&first.to_ascii_uppercase(), "")
            } else {
                cut(name, "")
            };
        }
        let good = |a: usize, b: usize| {
            let t = words[a..b].join(" ");
            (fits(&t) && !has(&t)).then_some(t)
        };
        if let Some(t) = (1..words.len()).rev().find_map(|k| good(0, k)) {
            return t;
        }
        let t = cut(name, "…");
        if !others().any(|m| m.starts_with(&t.to_lowercase())) {
            return format!("{t}…");
        }
        for a in 1..words.len() {
            for b in (a + 1..=words.len()).rev() {
                if let Some(t) = good(a, b).filter(|t| t.chars().count() > 2) {
                    return t;
                }
            }
        }
        let last: Vec<char> = words.last().map_or(Vec::new(), |w| w.chars().collect());
        let end: String = last[last.len().saturating_sub(3)..].iter().collect();
        format!("{}…{end}", cut(name, &format!("…{end}")))
    };
    (0..names.len()).map(one).collect()
}

/// The column touched last, in words: its device and output, then its tag and its place.
pub fn column_words(m: &Matrix, col: &str) -> Option<(String, String)> {
    for d in m.receives.iter().flat_map(|l| &l.devices) {
        for b in &d.blocks {
            if let Some(c) = b.channels.iter().find(|c| c.key == col) {
                let mut rest = String::new();
                let kind = match b.kind {
                    BlockKind::App => b.name.as_str(),
                    _ => "",
                };
                let place = if d.located == super::location::NO_LOCATION {
                    ""
                } else {
                    d.located.as_str()
                };
                for t in [kind, place] {
                    if !t.is_empty() {
                        rest.push_str(" · ");
                        rest.push_str(t);
                    }
                }
                return Some(([&d.name, " · ", &c.label].concat(), rest));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests;
