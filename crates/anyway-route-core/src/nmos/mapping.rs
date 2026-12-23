// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The patch as an NMOS IS-08 channel map, and a change to that map as one edit of the patch.
//! The patch is the only record of what is routed: the map is computed from it each time.
//!
//! - **Outputs**: `out-<n>`, one for each Receiver's pair of the sound device's outputs (the
//!   pair that starts at output n); `send-<uid>`, one for each send, its channels the inputs it
//!   carries, its Source the send's.
//! - **Inputs**: `card`, the sound device's inputs, which go to sends only; `stream-<uuid>`,
//!   one for each stream, which go to the sound device's outputs only. A stream is one device's
//!   ([`StreamKey`]: its name, and the origin and session number of its description), so that a
//!   map written back never plays another device's of the same name.
//!
//! A map changes what it names and nothing else ([`Patch::with_map`]).
//!
//! A stream no output plays any more leaves the patch, as it does by a click on the page; so
//! that a controller can route it again, the streams shown are kept in memory ([`Known`]): what
//! can be chosen, never what is routed.

use std::collections::{BTreeMap, VecDeque};
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use anyway_control_face::Source as FaceSource;
use anyway_control_nmos::api::Api;
use anyway_control_nmos::is04::Registration;
use anyway_control_nmos::is05::NmosError;
use anyway_control_nmos::is08::{Action, Input, InputCaps, Io, MapFace, Output, Parent, Route};
use anyway_control_nmos::{IdScheme, TaiTime, Uuid};

use super::connection::{first_stream, refused};
use super::{bit_depth, holder, ids, receiver_firsts, receiver_id, receiver_label};
use crate::core::{lock, Core, Shared};
use crate::patch::{MapLine, MapStream, Patch, SendStream, StreamKey, MAX_CHANNELS};

/// The Input of the sound device's inputs.
pub const CARD: &str = "card";
/// The streams kept in [`Known`] that the patch no longer holds.
pub const MAX_KNOWN: usize = 32;
/// Of the changes one address makes over NMOS (IS-05 and IS-08) in [`TOLD_MS`], this many have their lines in the
/// history; the rest are counted, and told in one line.
pub const MAX_TOLD: u32 = 5;
pub const TOLD_MS: u64 = 60_000;
/// The addresses counted so at once; those of any more are counted together.
const MAX_TELLERS: usize = 16;

/// The identifier of the Output that starts at output `first`.
pub fn output_id(first: u16) -> String {
    format!("out-{first}")
}

/// The identifier of a send's Output.
pub fn send_id(send: &SendStream) -> String {
    format!("send-{}", send.uid)
}

/// The identifier of a stream's Input: from what makes it that stream and nothing that is there
/// beside it, so it is the same whenever the engine receives it, and never another's.
pub fn stream_id(ids: &IdScheme, key: &StreamKey) -> String {
    let of = match key.origin {
        Some((from, session)) => format!("stream:{from}:{session}:{}", key.name),
        None => format!("stream:{}", key.name),
    };
    format!("stream-{}", Uuid::new_v5(&ids.node(), of.as_bytes()))
}

/// A stream shown as an Input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stream {
    /// Which it is, and its last description, if one is known.
    pub stream: MapStream,
    /// The subscriptions to it.
    subs: Vec<u32>,
    /// One of them followed its sender to this name (the resolver's rule 5).
    renamed: bool,
    /// Its channels: by its description, and at least those the patch routes.
    pub channels: u16,
}

/// The streams the patch receives, each once, in its order.
fn streams(core: &Core) -> Vec<Stream> {
    let patch = core.patch();
    let mut all: Vec<Stream> = Vec::new();
    for s in &patch.subscriptions {
        let stream = MapStream::of(s);
        let renamed = core.state(s.id).is_some_and(|s| s.flags.renamed);
        let sdp = stream.sdps.first().and_then(Option::as_deref);
        let described = sdp.and_then(first_stream);
        let routed = s.map.iter().map(|m| m.channel).max().unwrap_or(0);
        let channels = described
            .map_or(0, |d| d.channels)
            .max(routed)
            .clamp(1, MAX_CHANNELS);
        match all.iter_mut().find(|k| k.stream.key == stream.key) {
            Some(k) => {
                k.channels = k.channels.max(channels);
                k.subs.push(s.id);
                k.renamed |= renamed;
            }
            None => all.push(Stream {
                stream,
                subs: vec![s.id],
                renamed,
                channels,
            }),
        }
    }
    all
}

/// The sends that are NMOS Senders (as [`super::describe`] lists them).
fn sends(patch: &Patch) -> impl Iterator<Item = &SendStream> {
    let listed = |s: &&SendStream| !s.is_unicast() && bit_depth(&s.format.encoding).is_some();
    patch.sends.iter().filter(listed)
}

/// What each channel of each Output carries.
type Map = BTreeMap<String, Vec<Option<Route>>>;

fn active_map(patch: &Patch, ids: &IdScheme) -> Map {
    let outputs = patch.active_outputs().len();
    let inputs = patch.active_inputs().len();
    let mut map: Map = receiver_firsts(outputs)
        .map(|first| {
            let channels = usize::from(first)..=(usize::from(first) + 1).min(outputs);
            let plays = channels
                .map(|o| {
                    let (s, channel) = patch.playing(o as u16)?;
                    let id = stream_id(ids, &s.stream_key());
                    Some(Route::new(id, u32::from(channel) - 1))
                })
                .collect();
            (output_id(first), plays)
        })
        .collect();
    map.extend(sends(patch).map(|s| {
        // An input the virtual card no longer has is silence.
        let carries = |i: &u16| {
            (1..=inputs)
                .contains(&usize::from(*i))
                .then(|| Route::new(CARD, u32::from(*i) - 1))
        };
        (send_id(s), s.sources.iter().map(carries).collect())
    }));
    map
}

/// The map and the streams of the engine, as a pass of the node reads them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mapped {
    map: Map,
    streams: Vec<Stream>,
}

impl Mapped {
    /// As the engine is now.
    pub fn of(core: &Core) -> Mapped {
        Mapped {
            map: active_map(core.patch(), &ids(core)),
            streams: streams(core),
        }
    }

    /// Bumps the IS-04 version of what changed since `before`, whoever changed it: the Device
    /// when any of the map did, and the Source of each send whose channels did (IS-08
    /// "Interoperability: NMOS IS-04", "Version Increments"). Returns them, to register again.
    pub fn bump(&self, before: &Mapped, api: &mut Api, now: TaiTime) -> Vec<Registration> {
        if self.map == before.map {
            return Vec::new();
        }
        let r = api.resources_mut();
        let mut out = Vec::new();
        for d in &mut r.devices {
            d.core.version = d.core.version.next_version(now);
            out.push(Registration::Device(d.clone()));
        }
        let scheme = IdScheme::new(r.node.core.id);
        for (id, map) in &self.map {
            let Some(uid) = id.strip_prefix("send-") else {
                continue;
            };
            // A new send's Source is new itself.
            if before.map.get(id).is_none_or(|b| b == map) {
                continue;
            }
            let source = scheme.source(uid);
            if let Some(s) = r.sources.iter_mut().find(|s| s.core.id == source) {
                s.core.version = s.core.version.next_version(now);
                out.push(Registration::Source(s.clone()));
            }
        }
        out
    }
}

/// The streams the engine receives or has received since it started, for the Inputs. At most
/// [`MAX_KNOWN`] that the patch does not hold; the one gone longest is let go first.
///
/// A subscription that follows its stream may find it to be another ([`StreamKey`]): its device
/// numbered its session anew, or it had no description yet. Then the key it had stands for the
/// new one, so that a map read before still means what plays. When another
/// device took the name over, or the stream was renamed, it does not: that map is refused.
#[derive(Debug, Default)]
pub struct Known {
    held: Vec<Stream>,
    gone: VecDeque<Stream>,
    /// Keys streams had, and the key each has now. At most [`MAX_KNOWN`], the oldest let go first.
    was: VecDeque<(StreamKey, StreamKey)>,
    /// Who changed the map in the last [`TOLD_MS`]: from when, and how often.
    tellers: BTreeMap<String, (u64, u32)>,
}

impl Known {
    /// Takes what the patch holds now.
    pub fn see(&mut self, mapped: &Mapped) {
        if self.held == mapped.streams {
            return;
        }
        let was = std::mem::replace(&mut self.held, mapped.streams.clone());
        let new: Vec<bool> = {
            let known = |k: &StreamKey| was.iter().chain(&self.gone).any(|s| s.stream.key == *k);
            self.held.iter().map(|h| !known(&h.stream.key)).collect()
        };
        for s in std::mem::take(&mut self.gone).into_iter().chain(was) {
            let key = &s.stream.key;
            if self.held.iter().any(|h| h.stream.key == *key) {
                continue;
            }
            let shares = |h: &Stream| h.subs.iter().any(|id| s.subs.contains(id));
            let mut held = self.held.iter().zip(&new);
            let now = held.find(|(h, new)| {
                h.stream.key.name == key.name
                    && match (key.origin, h.stream.key.origin) {
                        (Some((was, _)), Some((is, _))) => was == is && (**new || shares(h)),
                        (None, Some(_)) => shares(h),
                        _ => false,
                    }
            });
            if let Some((h, _)) = now {
                let now = h.stream.key.clone();
                self.became(s.stream.key, now);
                continue;
            }
            // Another device took the name over, or its sender gave it another name: it is not
            // there to be routed again. (A subscription a person pointed at another stream
            // leaves the one it had.)
            let instead = |h: &Stream| {
                let same_name = h.stream.key.name == key.name;
                let same_session = key.origin.is_some() && h.stream.key.origin == key.origin;
                shares(h) && (same_name || same_session || h.renamed)
            };
            if !self.held.iter().any(instead) {
                self.gone.push_back(s);
            }
        }
        while self.gone.len() > MAX_KNOWN {
            self.gone.pop_front();
        }
    }

    /// `old` is `now` from here on.
    fn became(&mut self, old: StreamKey, now: StreamKey) {
        self.was.retain(|(k, _)| *k != old && *k != now);
        for (_, to) in self.was.iter_mut().filter(|(_, to)| *to == old) {
            *to = now.clone();
        }
        self.was.push_back((old, now));
        while self.was.len() > MAX_KNOWN {
            self.was.pop_front();
        }
    }

    /// The Input an old identifier stands for now, if it is one and that is still known.
    fn now(&self, ids: &IdScheme, old: &str) -> Option<String> {
        let (_, now) = self.was.iter().find(|(k, _)| stream_id(ids, k) == old)?;
        let known = self.all().any(|s| s.stream.key == *now);
        known.then(|| stream_id(ids, now))
    }

    fn all(&self) -> impl Iterator<Item = &Stream> {
        self.held.iter().chain(&self.gone)
    }

    /// Whom a change by `who` is counted for.
    fn teller(&self, who: &FaceSource) -> String {
        let address = who.peer.rsplit_once(':').map_or("", |(a, _)| a);
        if self.tellers.contains_key(address) || self.tellers.len() < MAX_TELLERS {
            address.to_string()
        } else {
            "others".to_string()
        }
    }

    /// Whether a map `who` schedules has its lines in the history; it counts as a change.
    pub fn tell_scheduled(&mut self, now_ms: u64, who: &FaceSource) -> bool {
        let tells = self.tells(who);
        self.changed(now_ms, who);
        tells
    }

    /// Whether the next change by `who` has its lines in the history.
    pub(super) fn tells(&self, who: &FaceSource) -> bool {
        let made = self.tellers.get(&self.teller(who));
        made.is_none_or(|(_, n)| *n < MAX_TOLD)
    }

    pub(super) fn changed(&mut self, now_ms: u64, who: &FaceSource) {
        let teller = self.teller(who);
        self.tellers.entry(teller).or_insert((now_ms, 0)).1 += 1;
    }

    /// The lines on the changes that had none, once their minute is over.
    fn untold(&mut self, now_ms: u64) -> Vec<String> {
        let mut lines = Vec::new();
        self.tellers.retain(|who, (from, n)| {
            let over = now_ms.saturating_sub(*from) >= TOLD_MS;
            if let Some(more) = n.checked_sub(MAX_TOLD).filter(|m| over && *m > 0) {
                let s = if more == 1 { "" } else { "s" };
                let by = if who.is_empty() { "a schedule" } else { who };
                lines.push(format!(
                    "NMOS: {more} more change{s} by {by} within a minute, not listed one by one"
                ));
            }
            !over
        });
        lines
    }
}

/// What a person calls the device at `address`: its name, when it is found by DNS-SD.
fn device_at(core: &Core, address: Ipv4Addr) -> String {
    let address = address.to_string();
    let host = |a: &str| a.split(':').next() == Some(address.as_str());
    let found = core.engines().iter().find(|e| host(&e.address));
    found.map_or(address.clone(), |e| e.name.clone())
}

/// The engine as an IS-08 Device: its Inputs, its Outputs and its active map.
pub fn io(core: &Core, known: &Known) -> Io {
    let patch = core.patch();
    let ids = ids(core);
    let mut map = active_map(patch, &ids);
    let mut mapped = |id: &str| map.remove(id).unwrap_or_default();
    let numbered = |n: u16| (1..=n).map(|c| format!("Ch {c}")).collect::<Vec<_>>();
    let labelled = |names: &[String], kind: &str, from: usize| -> Vec<String> {
        let label = |(i, n): (usize, &String)| match n.trim() {
            "" => format!("{kind} {}", from + i),
            n => n.to_string(),
        };
        names.iter().enumerate().map(label).collect()
    };

    let firsts: Vec<u16> = receiver_firsts(patch.active_outputs().len()).collect();
    let mut inputs = BTreeMap::new();
    for s in known.all() {
        let key = &s.stream.key;
        let plays = |first: &&u16| holder(patch, **first).is_some_and(|h| h.stream_key() == *key);
        // Two devices may send one name: each is then shown with its device.
        let twice = known
            .all()
            .any(|o| o.stream.key.name == key.name && o.stream.key != *key);
        let name = match key.origin {
            Some((from, _)) if twice => format!("{} ({})", key.name, device_at(core, from)),
            _ => key.name.clone(),
        };
        let parent = firsts
            .iter()
            .find(plays)
            .map_or(Parent::None, |f| Parent::Receiver(receiver_id(&ids, *f)));
        inputs.insert(
            stream_id(&ids, key),
            Input {
                name,
                description: "A stream the engine receives".into(),
                parent,
                channels: numbered(s.channels),
                caps: InputCaps::FREE,
            },
        );
    }
    let streams: Vec<Option<String>> = inputs.keys().cloned().map(Some).chain([None]).collect();
    if !patch.active_inputs().is_empty() {
        inputs.insert(
            CARD.into(),
            Input {
                name: "Sound inputs".into(),
                description: "The inputs of the engine's sound device".into(),
                parent: Parent::None,
                channels: labelled(patch.active_inputs(), "In", 1),
                caps: InputCaps::FREE,
            },
        );
    }

    let mut outputs = BTreeMap::new();
    for &first in &firsts {
        let id = output_id(first);
        let names = &patch.active_outputs()[usize::from(first) - 1..];
        let channels = labelled(&names[..names.len().min(2)], "Out", usize::from(first));
        outputs.insert(
            id.clone(),
            Output {
                name: receiver_label(first, patch.active_outputs().len()),
                description: "Outputs of the engine's sound device".into(),
                source_id: None,
                channels,
                routable_inputs: Some(streams.clone()),
                map: mapped(&id),
            },
        );
    }
    for s in sends(patch) {
        let id = send_id(s);
        outputs.insert(
            id.clone(),
            Output {
                name: s.name.clone(),
                description: "A stream the engine sends".into(),
                source_id: Some(ids.source(&s.uid)),
                channels: numbered(s.sources.len() as u16),
                routable_inputs: Some(vec![Some(CARD.into())]),
                map: mapped(&id),
            },
        );
    }
    Io { inputs, outputs }
}

/// Makes every entry of `action` as one edit of the patch, or none (`Core::take_map`): the
/// outputs, and the sends' inputs with them, saved once. A controller that writes the whole map
/// back changes nothing. `told`: with lines in the history.
pub fn apply(
    core: &mut Core,
    (now_ms, unix_ms): (u64, u64),
    known: &Known,
    action: &Action,
    told: bool,
) -> Result<(), NmosError> {
    let ids = ids(core);
    let patch = core.patch();
    let gone = |what: &str| NmosError::bad_request(format!("{what} is no longer there"));
    let mut lines = Vec::new();
    let mut resourced: BTreeMap<u32, Vec<u16>> = BTreeMap::new();
    for (output, at, to) in action.entries() {
        if let Some(first) = output.strip_prefix("out-") {
            let number = first
                .parse::<u16>()
                .ok()
                .and_then(|f| f.checked_add(u16::try_from(at).ok()?))
                .ok_or_else(|| gone(output))?;
            let to = match to {
                None => None,
                Some(r) => {
                    let s = known
                        .all()
                        .find(|s| stream_id(&ids, &s.stream.key) == r.input)
                        .ok_or_else(|| gone(&r.input))?;
                    let channel = u16::try_from(r.channel).ok().and_then(|c| c.checked_add(1));
                    Some((s.stream.clone(), channel.ok_or_else(|| gone(&r.input))?))
                }
            };
            lines.push(MapLine { output: number, to });
            continue;
        }
        let send = sends(patch)
            .find(|s| send_id(s) == output)
            .ok_or_else(|| gone(output))?;
        let sources = resourced
            .entry(send.id)
            .or_insert_with(|| send.sources.clone());
        let (Some(slot), Some(r)) = (sources.get_mut(at as usize), to) else {
            return Err(gone(output));
        };
        *slot = u16::try_from(r.channel)
            .ok()
            .and_then(|c| c.checked_add(1))
            .ok_or_else(|| gone(CARD))?;
    }
    let resourced: Vec<(u32, Vec<u16>)> = resourced.into_iter().collect();
    core.take_map(now_ms, unix_ms, &lines, &resourced, told)
        .map(|_| ())
        .map_err(refused)
}

/// [`Known`], shared by the node's passes and its listener.
pub type SharedKnown = Arc<Mutex<Known>>;

pub fn known_of(known: &Mutex<Known>) -> MutexGuard<'_, Known> {
    known.lock().unwrap_or_else(|p| p.into_inner())
}

/// The Channel Mapping API's way to the engine, for one request or one scheduled activation.
pub struct CoreMap {
    pub core: Shared,
    pub known: SharedKnown,
    /// The engine's monotonic and wall clocks, in milliseconds.
    pub now: Arc<dyn Fn() -> (u64, u64) + Send + Sync>,
    /// TAI now.
    pub tai: Arc<dyn Fn() -> TaiTime + Send + Sync>,
    /// Moves with each change made (as the Connection API's face moves it).
    pub edits: Arc<AtomicU64>,
    /// Whom the history names.
    pub who: FaceSource,
}

impl CoreMap {
    /// Says how many changes had no lines of their own, once their minute is over. For a pass
    /// of the node.
    pub fn tell_rest(&self) {
        let mut c = lock(&self.core);
        let now = (self.now)();
        for line in known_of(&self.known).untold(now.0) {
            c.say(now.1, 0, line);
        }
    }
}

impl MapFace for CoreMap {
    fn io(&mut self) -> Io {
        let c = lock(&self.core);
        let mut known = known_of(&self.known);
        known.see(&Mapped::of(&c));
        io(&c, &known)
    }

    fn renamed(&mut self, action: Action) -> Action {
        let c = lock(&self.core);
        let mut known = known_of(&self.known);
        known.see(&Mapped::of(&c));
        let ids = ids(&c);
        action.with_inputs(|id| known.now(&ids, id))
    }

    fn apply(&mut self, action: &Action, _due: TaiTime) -> Result<TaiTime, NmosError> {
        let mut c = lock(&self.core);
        let mut known = known_of(&self.known);
        known.see(&Mapped::of(&c));
        let before = Mapped::of(&c);
        let now = (self.now)();
        let told = known.tells(&self.who);
        c.made_by(self.who.clone(), |c| apply(c, now, &known, action, told))?;
        let after = Mapped::of(&c);
        known.see(&after);
        if after != before {
            known.changed(now.0, &self.who);
            // Moved before the core's lock goes: a snapshot taken after this sees it.
            self.edits.fetch_add(1, Ordering::SeqCst);
        }
        Ok((self.tai)())
    }
}
