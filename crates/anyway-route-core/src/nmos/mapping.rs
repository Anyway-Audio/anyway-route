// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The patch as an NMOS IS-08 channel map, and a change to that map as one edit of the patch.
//! The patch is the only record of what is routed: the map is computed from it each time.
//!
//! - **Outputs**: `out-<n>`, one for each Receiver's pair of the sound device's outputs (the
//!   pair that starts at output n); `send-<uid>`, one for each send, its channels the inputs it
//!   carries, its Source the send's.
//! - **Inputs**: `card`, the sound device's inputs, which go to sends only; `stream-<uuid>`,
//!   one for each stream (by session name, as the patch and the page name one), which go to
//!   the sound device's outputs only.
//!
//! A stream no output plays any more leaves the patch, as it does by a click on the page; so
//! that a controller can route it again, the streams shown are kept in memory ([`Known`]): what
//! can be chosen, never what is routed.

use std::collections::{BTreeMap, VecDeque};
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
use crate::patch::{Patch, RouteLine, SendStream, MAX_CHANNELS};

/// The Input of the sound device's inputs.
pub const CARD: &str = "card";
/// The streams kept in [`Known`] that the patch no longer holds.
pub const MAX_KNOWN: usize = 32;

/// The identifier of the Output that starts at output `first`.
pub fn output_id(first: u16) -> String {
    format!("out-{first}")
}

/// The identifier of a send's Output.
pub fn send_id(send: &SendStream) -> String {
    format!("send-{}", send.uid)
}

/// The identifier of a stream's Input: from its session name, so it is the same whenever the
/// engine receives a stream of that name.
pub fn stream_id(ids: &IdScheme, name: &str) -> String {
    let id = Uuid::new_v5(&ids.node(), format!("stream:{name}").as_bytes());
    format!("stream-{id}")
}

/// A stream shown as an Input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stream {
    /// Its session name.
    pub name: String,
    /// Its last description, if one is known.
    pub sdp: Option<String>,
    /// Its channels: by its description, and at least those the patch routes.
    pub channels: u16,
}

/// The streams the patch receives, each once, in its order.
fn streams(patch: &Patch) -> Vec<Stream> {
    let mut all: Vec<Stream> = Vec::new();
    for s in &patch.subscriptions {
        let sdp = s.paths.first().and_then(|p| p.sdp.clone());
        let described = sdp.as_deref().and_then(first_stream);
        let routed = s.map.iter().map(|m| m.channel).max().unwrap_or(0);
        let channels = described
            .map_or(0, |d| d.channels)
            .max(routed)
            .clamp(1, MAX_CHANNELS);
        match all.iter_mut().find(|k| k.name == s.name) {
            Some(k) => {
                k.channels = k.channels.max(channels);
                k.sdp = k.sdp.take().or(sdp);
            }
            None => all.push(Stream {
                name: s.name.clone(),
                sdp,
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
                    let (name, channel) = patch.plays(o as u16)?;
                    Some(Route::new(stream_id(ids, name), u32::from(channel) - 1))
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
            streams: streams(core.patch()),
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
#[derive(Debug, Default)]
pub struct Known {
    held: Vec<Stream>,
    gone: VecDeque<Stream>,
}

impl Known {
    /// Takes what the patch holds now.
    pub fn see(&mut self, mapped: &Mapped) {
        if self.held == mapped.streams {
            return;
        }
        let was = std::mem::replace(&mut self.held, mapped.streams.clone());
        let held = &self.held;
        let is_held = |s: &Stream| held.iter().any(|h| h.name == s.name);
        self.gone.retain(|s| !is_held(s));
        self.gone.extend(was.into_iter().filter(|s| !is_held(s)));
        while self.gone.len() > MAX_KNOWN {
            self.gone.pop_front();
        }
    }

    fn all(&self) -> impl Iterator<Item = &Stream> {
        self.held.iter().chain(&self.gone)
    }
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
        let plays = |first: &&u16| holder(patch, **first).is_some_and(|h| h.name == s.name);
        let parent = firsts
            .iter()
            .find(plays)
            .map_or(Parent::None, |f| Parent::Receiver(receiver_id(&ids, *f)));
        inputs.insert(
            stream_id(&ids, &s.name),
            Input {
                name: s.name.clone(),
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

/// Makes every entry of `action` as one edit of the patch, or none: the outputs by the rules
/// of the page's clicks (`Core::take_with`), the sends' inputs with them, saved once. An entry
/// that asks for what is there already is left out, so a controller that writes the whole map
/// back changes nothing.
pub fn apply(
    core: &mut Core,
    (now_ms, unix_ms): (u64, u64),
    known: &Known,
    action: &Action,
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
                        .find(|s| stream_id(&ids, &s.name) == r.input)
                        .ok_or_else(|| gone(&r.input))?;
                    let channel = u16::try_from(r.channel).ok().and_then(|c| c.checked_add(1));
                    Some((s.name.clone(), channel.ok_or_else(|| gone(&r.input))?))
                }
            };
            let plays = patch.plays(number).map(|(n, c)| (n.to_string(), c));
            if plays != to {
                lines.push(RouteLine {
                    output: number,
                    to,
                    expects: None,
                });
            }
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
    let described = |name: &str| known.all().find(|s| s.name == name)?.sdp.clone();
    core.take_with(
        now_ms,
        unix_ms,
        &lines,
        &resourced,
        &described,
        " (NMOS channel map)",
    )
    .map(|_| ())
    .map_err(refused)
}

/// [`Known`], shared by the node's passes and its listener.
pub type SharedKnown = Arc<Mutex<Known>>;

fn known_of(known: &Mutex<Known>) -> MutexGuard<'_, Known> {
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

impl MapFace for CoreMap {
    fn io(&mut self) -> Io {
        let c = lock(&self.core);
        let mut known = known_of(&self.known);
        known.see(&Mapped::of(&c));
        io(&c, &known)
    }

    fn apply(&mut self, action: &Action, _due: TaiTime) -> Result<TaiTime, NmosError> {
        let mut c = lock(&self.core);
        let mut known = known_of(&self.known);
        known.see(&Mapped::of(&c));
        let before = Mapped::of(&c);
        let now = (self.now)();
        c.made_by(self.who.clone(), |c| apply(c, now, &known, action))?;
        let after = Mapped::of(&c);
        known.see(&after);
        if after != before {
            // Moved before the core's lock goes: a snapshot taken after this sees it.
            self.edits.fetch_add(1, Ordering::SeqCst);
        }
        Ok((self.tai)())
    }
}
