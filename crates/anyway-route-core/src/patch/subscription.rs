// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The patch's subscriptions: whom each follows, which output plays which channel, its paths.

use super::*;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Subscription {
    /// 1 and up, never reused while the file lives; the AES70 endpoint ID of path 1.
    pub id: u32,
    pub label: String,
    /// The stream's session name (SDP s=), matched exactly.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<String>,
    pub enabled: bool,
    /// What it goes by. None (as an older file): its name once that has ever been announced (it
    /// has an `identity`), its address until.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_follow"
    )]
    pub follow: Option<Follow>,
    /// Whether it was last timed by PTP.
    pub last_ptp: bool,
    /// 0 = none.
    pub redundant_set: u16,
    /// The delay a person chose, in microseconds ([`DELAY_US`]); None: automatic. New in version 7;
    /// in an older file it is read past.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_delay"
    )]
    pub delay_us: Option<u32>,
    #[serde(default)]
    pub map: Vec<MapEntry>,
    /// 1 or 2; the engine runs the first.
    #[serde(default, rename = "path")]
    pub paths: Vec<PathEntry>,
}

/// What a subscription goes by, to tell whose audio is its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Follow {
    /// Its stream's name, as the network announces it.
    Name,
    /// Its address, whoever sends there: set by an NMOS controller that named no device.
    Address,
    /// The SDP it was made with: its address, until its name is announced as the same stream's,
    /// which makes it [`Follow::Name`]: at the SDP's group and port, or from its origin with its
    /// session. The name announced otherwise may be another stream's.
    Sdp,
}

/// A `follow` that is none of these is none, not a damaged file.
pub(super) fn lenient_follow<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<Follow>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Given {
        Follow(Follow),
        Other(serde::de::IgnoredAny),
    }
    Ok(match Given::deserialize(d)? {
        Given::Follow(f) => Some(f),
        Given::Other(_) => None,
    })
}

/// Both numbers are 1-based.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapEntry {
    pub output: u16,
    pub channel: u16,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PathEntry {
    /// AES70 endpoint ID; path 1's equals Subscription::id.
    pub endpoint: u32,
    /// Last known description, as StreamInfo::to_sdp() wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sdp: Option<String>,
}

impl Subscription {
    /// Which stream it is to (its first path's).
    pub fn stream_key(&self) -> StreamKey {
        let sdp = self.paths.first().and_then(|p| p.sdp.as_deref());
        let stream = sdp.and_then(|s| {
            let s = anyway_stream_proto::sdp::Sdp::parse(s).ok()?;
            s.streams().into_iter().next()
        });
        StreamKey {
            name: self.name.clone(),
            origin: stream.map(|s| (s.origin, s.session_id)),
        }
    }

    /// Checks its text against the limits: MAX_TEXT bytes and no control characters in
    /// the name, label and identity, MAX_SDP bytes in each path's description.
    pub fn check(&self) -> Result<(), PatchError> {
        self.check_from(None)
    }

    /// As [`Subscription::check`], for one changed from `old`: a name, label or identity that
    /// is as it was is held to the file's rule only ([`check_text_change`]).
    pub fn check_change(&self, old: &Subscription) -> Result<(), PatchError> {
        self.check_from(Some(old))
    }

    /// As a file may hold it ([`check_text_saved`]).
    pub fn check_saved(&self) -> Result<(), PatchError> {
        self.check_from(Some(self))
    }

    pub(super) fn check_from(&self, old: Option<&Subscription>) -> Result<(), PatchError> {
        let text = |field, now: &str, was: Option<&str>| match was {
            Some(was) => check_text_change(field, now, was),
            None => check_text(field, now),
        };
        text("name", &self.name, old.map(|o| o.name.as_str()))?;
        text("label", &self.label, old.map(|o| o.label.as_str()))?;
        if let Some(id) = &self.identity {
            text("identity", id, old.and_then(|o| o.identity.as_deref()))?;
        }
        for p in &self.paths {
            check_sdp(p.sdp.as_deref())?;
        }
        Ok(())
    }
}

impl Patch {
    pub(super) fn check_map(&self, map: &[MapEntry]) -> Result<(), PatchError> {
        for (i, e) in map.iter().enumerate() {
            if self.output_name(e.output).is_none() {
                return Err(PatchError::UnknownOutput(e.output));
            }
            if e.channel == 0 {
                return Err(PatchError::BadChannel(e.channel));
            }
            if map[..i].iter().any(|p| p.output == e.output) {
                return Err(PatchError::DuplicateOutputInMap(e.output));
            }
        }
        Ok(())
    }

    /// Removes the outputs in `map` from every subscription but `except`; returns the ids that lost some.
    pub(super) fn take_outputs(&mut self, except: u32, map: &[MapEntry]) -> Vec<u32> {
        let mut lost = Vec::new();
        for s in self.subscriptions.iter_mut().filter(|s| s.id != except) {
            let before = s.map.len();
            s.map.retain(|e| !map.iter().any(|m| m.output == e.output));
            if s.map.len() != before {
                lost.push(s.id);
            }
        }
        lost
    }

    /// Adds it, taking each output in its map away from every other subscription. Returns the ids that lost outputs.
    pub fn add(&mut self, sub: Subscription) -> Result<Vec<u32>, PatchError> {
        if sub.name.is_empty() {
            return Err(PatchError::EmptyName);
        }
        sub.check()?;
        let most = self.profile.subscriptions();
        if self.subscriptions.len() >= most || self.last_id == u32::MAX {
            return Err(PatchError::TooMany(most));
        }
        let first_ok = sub.paths.first().is_some_and(|p| p.endpoint == sub.id);
        if sub.id <= self.last_id || !first_ok {
            return Err(PatchError::BadId(sub.id));
        }
        self.check_map(&sub.map)?;
        let lost = self.take_outputs(sub.id, &sub.map);
        self.last_id = sub.paths.iter().map(|p| p.endpoint).fold(sub.id, u32::max);
        self.subscriptions.push(sub);
        Ok(lost)
    }

    pub fn remove(&mut self, id: u32) -> Result<Subscription, PatchError> {
        let i = self
            .subscriptions
            .iter()
            .position(|s| s.id == id)
            .ok_or(PatchError::UnknownId(id))?;
        Ok(self.subscriptions.remove(i))
    }

    pub fn set_map(&mut self, id: u32, map: Vec<MapEntry>) -> Result<Vec<u32>, PatchError> {
        if self.get(id).is_none() {
            return Err(PatchError::UnknownId(id));
        }
        self.check_map(&map)?;
        let lost = self.take_outputs(id, &map);
        self.get_mut(id).expect("checked above").map = map;
        Ok(lost)
    }

    /// What `output` plays: the stream's name and the channel of the subscription, turned on,
    /// whose map has the output. None: nothing (a subscription turned off plays nothing).
    pub fn plays(&self, output: u16) -> Option<(&str, u16)> {
        let (s, channel) = self.playing(output)?;
        Some((s.name.as_str(), channel))
    }

    /// The subscription, turned on, that plays `output`, and the channel.
    pub fn playing(&self, output: u16) -> Option<(&Subscription, u16)> {
        self.subscriptions
            .iter()
            .filter(|s| s.enabled)
            .find_map(|s| {
                let e = s.map.iter().find(|e| e.output == output)?;
                Some((s, e.channel))
            })
    }

    /// Takes `output` out of subscription `id`'s map; left with no output at all, the
    /// subscription is removed.
    pub(super) fn drop_output(&mut self, id: u32, output: u16) {
        self.unroute(id, output);
        self.subscriptions
            .retain(|s| s.id != id || !s.map.is_empty());
    }

    /// As [`Patch::drop_output`], by a click: one that nobody announces stays without outputs. There
    /// is no other way back to it than its description, and it goes only when a person removes it.
    pub(super) fn click_off(&mut self, id: u32, output: u16) {
        match self.get(id).map(|s| s.follow) {
            Some(Some(Follow::Sdp)) => self.unroute(id, output),
            _ => self.drop_output(id, output),
        }
    }

    fn unroute(&mut self, id: u32, output: u16) {
        if let Some(s) = self.get_mut(id) {
            s.map.retain(|e| e.output != output);
        }
    }

    /// Gives subscription `id` a second path, whose endpoint is `next_id()`, with this
    /// description. Returns the new endpoint.
    pub fn add_path(&mut self, id: u32, sdp: Option<String>) -> Result<u32, PatchError> {
        check_sdp(sdp.as_deref())?;
        let endpoint = self.next_id();
        let top = self.last_id == u32::MAX;
        let s = self.get_mut(id).ok_or(PatchError::UnknownId(id))?;
        if s.paths.len() >= 2 || top {
            return Err(PatchError::TooMany(self.profile.subscriptions()));
        }
        s.paths.push(PathEntry { endpoint, sdp });
        self.last_id = endpoint;
        Ok(endpoint)
    }

    /// Removes the second path whose endpoint this is. Returns its subscription's id.
    pub fn remove_path(&mut self, endpoint: u32) -> Result<u32, PatchError> {
        let s = self
            .subscriptions
            .iter_mut()
            .find(|s| s.paths.get(1).is_some_and(|p| p.endpoint == endpoint))
            .ok_or(PatchError::UnknownId(endpoint))?;
        s.paths.truncate(1);
        Ok(s.id)
    }

    pub fn get(&self, id: u32) -> Option<&Subscription> {
        self.subscriptions.iter().find(|s| s.id == id)
    }

    pub fn get_mut(&mut self, id: u32) -> Option<&mut Subscription> {
        self.subscriptions.iter_mut().find(|s| s.id == id)
    }

    /// By the outputs as [`Patch::feed_map`] has them: the subscription that is on and is to play each.
    pub fn wanted(&self) -> Vec<Option<u32>> {
        let mut out = Vec::new();
        for s in self.subscriptions.iter().filter(|s| s.enabled) {
            let map = self.feed_map(s.id).unwrap_or_default();
            out.resize(out.len().max(map.len()), None);
            for (to, _) in out.iter_mut().zip(map).filter(|(_, c)| c.is_some()) {
                *to = Some(s.id);
            }
        }
        out
    }

    /// map[output index] = Some(stream channel index), both 0-based. Its length is outputs.len(),
    /// the card's, or with other sound outputs known up to the last of theirs; the runner takes
    /// it apart by [`BLOCK_OUTPUTS`].
    pub fn feed_map(&self, id: u32) -> Option<Vec<Option<u16>>> {
        let s = self.get(id)?;
        let ends = self.known_outputs.iter().map(|k| {
            let last = usize::from(k.block) * usize::from(BLOCK_OUTPUTS);
            last + k.outputs.len()
        });
        let mut out = vec![None; ends.fold(self.outputs.len(), usize::max)];
        for e in &s.map {
            if let Some(slot) = usize::from(e.output)
                .checked_sub(1)
                .and_then(|i| out.get_mut(i))
            {
                *slot = e.channel.checked_sub(1);
            }
        }
        Some(out)
    }
}
