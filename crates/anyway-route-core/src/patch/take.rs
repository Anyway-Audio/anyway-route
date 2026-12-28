// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Many routes changed at once: the edit a take makes of a patch.

use super::*;

/// The most routes one take changes: an engine's most outputs.
pub const MAX_TAKE_LINES: usize = 64;

/// The highest channel of a stream a route may name.
pub const MAX_ROUTE_CHANNEL: u16 = 64;

/// What an output plays: a stream's session name and its channel (1 and up), or nothing.
pub type Played = Option<(String, u16)>;

/// One route of a take ([`Patch::with_routes`]): what one output is to play.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteLine {
    /// The output, 1 and up.
    pub output: u16,
    /// The stream's session name and its channel (1 and up); None: nothing.
    pub to: Played,
    /// What the output played when the line was made up ([`Patch::plays`]), to be compared
    /// before anything is changed; None: not asked.
    pub expects: Option<Played>,
}

/// Which stream a subscription is to, where two devices may send one session name: the name, and
/// the origin and the session number of its description (SDP `o=`), once it has one.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StreamKey {
    pub name: String,
    pub origin: Option<(Ipv4Addr, u64)>,
}

/// A stream a channel map can route: its key, and what a new subscription to it starts from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapStream {
    pub key: StreamKey,
    pub identity: Option<String>,
    /// What it goes by, as the subscription it was found in.
    pub follow: Option<Follow>,
    /// The description of each of its paths, one or two.
    pub sdps: Vec<Option<String>>,
}

impl MapStream {
    pub fn of(s: &Subscription) -> MapStream {
        MapStream {
            key: s.stream_key(),
            identity: s.identity.clone(),
            follow: s.follow,
            sdps: s.paths.iter().map(|p| p.sdp.clone()).collect(),
        }
    }
}

/// One output of a channel map ([`Patch::with_map`]): the stream and its channel (from 1) it is
/// to play, or nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapLine {
    pub output: u16,
    pub to: Option<(MapStream, u16)>,
}

/// A stream a take routes, as a new subscription to it starts ([`Patch::routed`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TakeSource {
    pub name: String,
    pub follow: Follow,
    pub identity: Option<String>,
    pub sdp: Option<String>,
}

/// A patch with the routes of a take made ([`Patch::with_routes`]), and what differs from the
/// patch it was made from.
#[derive(Clone, Debug, PartialEq)]
pub struct RoutesEdit {
    pub patch: Patch,
    /// The subscriptions whose map changed or that were turned on, in the patch's order.
    pub changed: Vec<u32>,
    /// The subscriptions added, oldest first.
    pub added: Vec<u32>,
    /// The subscriptions removed (left with no output), as they were.
    pub removed: Vec<Subscription>,
    /// Each output that now plays something else: the output, what it played, what it plays.
    pub outputs: Vec<(u16, Played, Played)>,
}

impl RoutesEdit {
    /// Nothing differs: the take asked for what was there already.
    pub fn is_empty(&self) -> bool {
        self.changed.is_empty() && self.added.is_empty() && self.removed.is_empty()
    }
}

impl Patch {
    /// This patch with every line of a channel map (NMOS IS-08) made, as one edit. A map says
    /// what each output it names is to play and nothing of any other, so this differs from a
    /// click ([`Patch::with_routes`]) in two ways:
    ///
    /// - It never turns a subscription on, since that starts its other outputs too. A stream
    ///   whose only subscription is off gets one of its own for the outputs named.
    /// - A stream is one device's ([`StreamKey`]), not whichever has the name.
    ///
    /// As with a click, an output is in one subscription's map at most: the one that had it
    /// loses it, and goes when it has none left. An output that plays nothing already is left
    /// as it is by a line to nothing, also when a subscription that is off has it.
    pub fn with_map(&self, lines: &[MapLine]) -> Result<RoutesEdit, PatchError> {
        for (i, l) in lines.iter().enumerate() {
            if !self.has_output(l.output) {
                return Err(PatchError::UnknownOutput(l.output));
            }
            if lines[..i].iter().any(|p| p.output == l.output) {
                return Err(PatchError::DuplicateOutputInTake(l.output));
            }
            if let Some((_, channel)) = &l.to {
                if !(1..=MAX_ROUTE_CHANNEL).contains(channel) {
                    return Err(PatchError::BadChannel(*channel));
                }
            }
        }
        let mut copy = self.clone();
        // A subscription's key is read from its description: once each.
        let mut keys: BTreeMap<u32, StreamKey> = copy
            .subscriptions
            .iter()
            .map(|s| (s.id, s.stream_key()))
            .collect();
        for l in lines {
            let has = |s: &&Subscription| s.map.iter().any(|e| e.output == l.output);
            let holder = copy.subscriptions.iter().find(has);
            let playing = holder.filter(|s| s.enabled).map(|s| s.id);
            let holder = holder.map(|s| s.id);
            let Some((stream, channel)) = &l.to else {
                if let Some(h) = playing {
                    copy.drop_output(h, l.output);
                }
                continue;
            };
            let entry = MapEntry {
                output: l.output,
                channel: *channel,
            };
            let to_it = |id: &u32| keys.get(id) == Some(&stream.key);
            let target = playing.filter(to_it).or_else(|| {
                let mut on = copy.subscriptions.iter().filter(|s| s.enabled);
                on.find(|s| to_it(&s.id)).map(|s| s.id)
            });
            if let Some(h) = holder.filter(|h| Some(*h) != target) {
                copy.drop_output(h, l.output);
            }
            if let Some(t) = target.and_then(|t| copy.get_mut(t)) {
                if !t.map.contains(&entry) {
                    t.map.retain(|e| e.output != l.output);
                    t.map.push(entry);
                }
                continue;
            }
            let taken = |n: &u16| copy.subscriptions.iter().any(|s| s.redundant_set == *n);
            let redundant_set = (1..=u16::MAX).find(|n| !taken(n)).unwrap_or(0);
            let id = copy.next_id();
            let last = u32::try_from(stream.sdps.len().clamp(1, 2) - 1)
                .ok()
                .and_then(|more| id.checked_add(more))
                .filter(|_| copy.last_id != u32::MAX)
                .ok_or(PatchError::TooMany(self.profile.subscriptions()))?;
            let sdp = |i: u32| stream.sdps.get(i as usize).cloned().flatten();
            let paths = (id..=last).map(|endpoint| PathEntry {
                endpoint,
                sdp: sdp(endpoint - id),
            });
            let sub = Subscription {
                id,
                label: String::new(),
                name: stream.key.name.clone(),
                identity: stream.identity.clone(),
                follow: stream.follow,
                enabled: true,
                last_ptp: false,
                redundant_set,
                delay_us: None,
                map: vec![entry],
                paths: paths.collect(),
            };
            sub.check()?;
            copy.last_id = last;
            keys.insert(id, sub.stream_key());
            copy.subscriptions.push(sub);
        }
        let outputs = lines.iter().map(|l| l.output);
        let played = self.played_in(&copy, outputs);
        self.edited(copy, played)
    }

    /// Of `outputs`, those that play something else in `copy`: what they played, and what they
    /// play there.
    pub(crate) fn played_in(
        &self,
        copy: &Patch,
        outputs: impl Iterator<Item = u16>,
    ) -> Vec<(u16, Played, Played)> {
        // Two devices' streams of one name read alike by the name alone.
        let plays = |p: &Patch, output: u16| -> Played {
            let (s, channel) = p.playing(output)?;
            let key = s.stream_key();
            let alike = |s: &Subscription| s.name == key.name && s.stream_key() != key;
            let twice = [self, copy]
                .into_iter()
                .any(|p| p.subscriptions.iter().any(alike));
            let name = match key.origin {
                Some((from, _)) if twice => format!("{} ({from})", key.name),
                _ => key.name,
            };
            Some((name, channel))
        };
        outputs
            .map(|o| (o, plays(self, o), plays(copy, o)))
            .filter(|(_, was, now)| was != now)
            .collect()
    }

    /// This patch with every route in `lines` made, as one edit: the routes a take asks for
    /// (Hold and Take, a saved set recalled).
    ///
    /// First every line's `expects` is compared with what its output plays now; one that
    /// differs refuses the whole take ([`PatchError::Changed`]). Then each line is made by the
    /// rules of one click (`view::route_plan`), on the patch as the lines before it left it:
    /// the subscription to that stream (the one that has the output already, else one turned
    /// on, else any) gets the output in its map, in place of whatever the output played in
    /// it, and is turned on; with none, one is added with that route alone. The subscription
    /// that had the output loses it, and one left with no output at all is removed (one that
    /// played on nothing before is left alone; a route on a channel a virtual card no longer
    /// has is an output still, and keeps its subscription). A line to nothing takes the
    /// output out of the subscription that has it.
    ///
    /// The limit of [`MAX_SUBSCRIPTIONS`] holds for the patch that results, not on the way: a
    /// full engine takes a change that ends within it.
    pub fn with_routes(&self, lines: &[RouteLine]) -> Result<RoutesEdit, PatchError> {
        if lines.len() > MAX_TAKE_LINES {
            return Err(PatchError::TooManyRoutes);
        }
        for (i, l) in lines.iter().enumerate() {
            if !self.has_output(l.output) {
                return Err(PatchError::UnknownOutput(l.output));
            }
            if lines[..i].iter().any(|p| p.output == l.output) {
                return Err(PatchError::DuplicateOutputInTake(l.output));
            }
            if let Some((name, channel)) = &l.to {
                if !(1..=MAX_ROUTE_CHANNEL).contains(channel) {
                    return Err(PatchError::BadChannel(*channel));
                }
                let bad = name.trim().is_empty()
                    || name.chars().count() > MAX_TEXT
                    || name.chars().any(char::is_control);
                if bad {
                    return Err(PatchError::BadStreamName(l.output));
                }
            }
        }
        let owned = |p: Option<(&str, u16)>| p.map(|(n, c)| (n.to_string(), c));
        for l in lines {
            if let Some(expected) = &l.expects {
                if owned(self.plays(l.output)) != *expected {
                    return Err(PatchError::Changed(l.output));
                }
            }
        }
        let mut sources: Vec<TakeSource> = Vec::new();
        let mut made = Vec::with_capacity(lines.len());
        for l in lines {
            let to = l.to.as_ref().map(|(name, channel)| {
                let at = sources.iter().position(|s| s.name == *name);
                let at = at.unwrap_or_else(|| {
                    sources.push(TakeSource {
                        name: name.clone(),
                        follow: Follow::Name,
                        identity: None,
                        sdp: None,
                    });
                    sources.len() - 1
                });
                (at, *channel)
            });
            made.push((l.output, to));
        }
        let copy = self.routed(&made, &sources, &|s, at| s.name == sources[at].name)?;
        let outputs = lines
            .iter()
            .filter_map(|l| {
                let (was, now) = (owned(self.plays(l.output)), owned(copy.plays(l.output)));
                (was != now).then_some((l.output, was, now))
            })
            .collect();
        self.edited(copy, outputs)
    }

    /// A copy with each of `lines` made in turn by the rules of one click (see
    /// [`Patch::with_routes`]): an output, and the place in `sources` of the stream it is to
    /// play, with the channel. `is`: whether a subscription of this patch is to that source. The
    /// outputs and channels have been checked.
    pub(crate) fn routed(
        &self,
        lines: &[(u16, Option<(usize, u16)>)],
        sources: &[TakeSource],
        is: &dyn Fn(&Subscription, usize) -> bool,
    ) -> Result<Patch, PatchError> {
        let mut copy = self.clone();
        // The subscriptions made here, and what each is to.
        let mut made: BTreeMap<u32, usize> = BTreeMap::new();
        for &(output, to) in lines {
            let has = |s: &&Subscription| s.map.iter().any(|e| e.output == output);
            let holder = copy.subscriptions.iter().find(has).map(|s| s.id);
            let Some((source, channel)) = to else {
                if let Some(h) = holder {
                    copy.drop_output(h, output);
                }
                continue;
            };
            let entry = MapEntry { output, channel };
            let to_it = |s: &&Subscription| match made.get(&s.id) {
                Some(of) => *of == source,
                None => is(s, source),
            };
            let held = holder.and_then(|h| copy.get(h)).filter(to_it);
            if held.is_some_and(|h| h.enabled && h.map.contains(&entry)) {
                continue;
            }
            let target = held.map(|h| h.id).or_else(|| {
                let mut its = copy.subscriptions.iter().filter(to_it);
                let first = its.clone().next().map(|s| s.id);
                its.find(|s| s.enabled).map(|s| s.id).or(first)
            });
            // A new subscription's redundant set is the lowest none has, counted before the one
            // that had the output goes: as the clicks leave it, which add the new one first.
            let redundant_set = copy.free_set();
            if let Some(h) = holder.filter(|h| Some(*h) != target) {
                copy.drop_output(h, output);
            }
            if let Some(t) = target.and_then(|t| copy.get_mut(t)) {
                if !t.map.contains(&entry) {
                    t.map.retain(|e| e.output != output);
                    t.map.push(entry);
                }
                t.enabled = true;
                continue;
            }
            if copy.last_id == u32::MAX {
                return Err(PatchError::TooMany(self.profile.subscriptions()));
            }
            let id = copy.next_id();
            let of = &sources[source];
            let sub = Subscription {
                id,
                label: String::new(),
                name: of.name.clone(),
                identity: of.identity.clone(),
                follow: Some(of.follow),
                enabled: true,
                last_ptp: false,
                redundant_set,
                delay_us: None,
                map: vec![entry],
                paths: vec![PathEntry {
                    endpoint: id,
                    sdp: of.sdp.clone(),
                }],
            };
            sub.check()?;
            copy.last_id = id;
            made.insert(id, source);
            copy.subscriptions.push(sub);
        }
        Ok(copy)
    }

    /// The lowest redundant set no subscription has.
    pub(crate) fn free_set(&self) -> u16 {
        let taken = |n: &u16| self.subscriptions.iter().any(|s| s.redundant_set == *n);
        (1..=u16::MAX).find(|n| !taken(n)).unwrap_or(0)
    }

    /// `copy`, made from this patch, as an edit: what differs. More subscriptions than the profile
    /// takes refuse it.
    pub(crate) fn edited(
        &self,
        copy: Patch,
        outputs: Vec<(u16, Played, Played)>,
    ) -> Result<RoutesEdit, PatchError> {
        // One that holds more already may shrink, or change.
        let most = self.profile.subscriptions();
        let len = copy.subscriptions.len();
        if len > most && len > self.subscriptions.len() {
            return Err(PatchError::TooMany(most));
        }
        let before = |id: u32| self.get(id);
        let changed = copy
            .subscriptions
            .iter()
            .filter(|s| before(s.id).is_some_and(|b| b != *s))
            .map(|s| s.id)
            .collect();
        let added = copy
            .subscriptions
            .iter()
            .filter(|s| before(s.id).is_none())
            .map(|s| s.id)
            .collect();
        let removed = self
            .subscriptions
            .iter()
            .filter(|s| copy.get(s.id).is_none())
            .cloned()
            .collect();
        Ok(RoutesEdit {
            patch: copy,
            changed,
            added,
            removed,
            outputs,
        })
    }
}
