// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The patch's sends: what each is, its inputs and its address.

use super::*;

/// A stream the engine sends: what it is, where it goes and which inputs it carries.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SendStream {
    /// 1 and up, from the same counter as subscriptions' ids, never reused while the file lives.
    pub id: u32,
    /// 32 hexadecimal digits, made once and never changed.
    pub uid: String,
    /// The SDP session id (o= line), 1 to u32::MAX, made once and never changed.
    pub session_id: u64,
    /// The stream's session name (SDP s=); only a rename changes it.
    pub name: String,
    pub enabled: bool,
    /// The multicast group, picked once; or, for a send a controller session asked for, the
    /// unicast address it goes to (see [`SendStream::is_unicast`]).
    pub group: Ipv4Addr,
    pub port: u16,
    /// Inputs of the device, 1-based, in the order of the stream's channels; 1 to
    /// MAX_SEND_CHANNELS of them.
    pub sources: Vec<u16>,
    #[serde(default)]
    pub format: Format,
}

/// What a send puts on the wire. A format this engine cannot send is kept, not refused.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Format {
    /// The SDP encoding name ("L24").
    pub encoding: String,
    pub sample_rate: u32,
    /// Samples per channel in a packet (48 at 48 kHz is 1 ms).
    pub frames_per_packet: u32,
}

impl Default for Format {
    fn default() -> Format {
        Format {
            encoding: "L24".to_string(),
            sample_rate: 48_000,
            frames_per_packet: 48,
        }
    }
}

impl SendStream {
    /// Whether it goes to a unicast address: a send a controller session asked for, which ends
    /// with the session and is never written to the patch file.
    pub fn is_unicast(&self) -> bool {
        !self.group.is_multicast()
    }

    /// Checks its name against the limits (not empty, MAX_TEXT bytes at most, no control
    /// characters), its group (multicast, or a unicast address a stream may go to) and its port
    /// (not 0).
    pub fn check(&self) -> Result<(), PatchError> {
        self.check_from(None)
    }

    /// As [`SendStream::check`], for one changed from `old`: a name that is as it was is held
    /// to the file's rule only ([`check_text_change`]).
    pub fn check_change(&self, old: &SendStream) -> Result<(), PatchError> {
        self.check_from(Some(&old.name))
    }

    /// As a file may hold it ([`check_text_saved`]).
    pub fn check_saved(&self) -> Result<(), PatchError> {
        self.check_from(Some(&self.name))
    }

    pub(super) fn check_from(&self, old_name: Option<&str>) -> Result<(), PatchError> {
        if self.name.is_empty() {
            return Err(PatchError::EmptyName);
        }
        match old_name {
            Some(old) => check_text_change("name", &self.name, old)?,
            None => check_text("name", &self.name)?,
        }
        check_text("encoding", &self.format.encoding)?;
        let unicast_ok = anyway_control_face::adaptation::unicast_destination(self.group);
        if !self.group.is_multicast() && !unicast_ok {
            return Err(PatchError::BadGroup(self.group));
        }
        if self.port == 0 {
            return Err(PatchError::BadPort);
        }
        Ok(())
    }
}

/// The groups a send or a Dante output block may be given: 239.69.0.1 to 239.69.255.254.
pub(super) const GROUPS: u32 = 256 * 254;

pub(super) fn nth_group(n: u32) -> Ipv4Addr {
    let n = n % GROUPS;
    Ipv4Addr::new(239, 69, (n / 254) as u8, (n % 254) as u8 + 1)
}

/// The first of them that is not in `taken`, counting on from a place `start` chose.
pub(crate) fn free_group(taken: &BTreeSet<Ipv4Addr>, start: u32) -> Ipv4Addr {
    let mut all = (0..GROUPS).map(|k| nth_group(start % GROUPS + k));
    all.find(|g| !taken.contains(g))
        .unwrap_or_else(|| nth_group(start))
}

impl Patch {
    /// Checks a pick of inputs for a send: 1 to MAX_SEND_CHANNELS of them, each an input of the
    /// device (1-based). The order is the stream's channel order and is kept.
    pub fn check_sources(&self, sources: &[u16]) -> Result<(), PatchError> {
        if sources.is_empty() || sources.len() > MAX_SEND_CHANNELS {
            return Err(PatchError::BadSources);
        }
        match sources
            .iter()
            .find(|&&s| s == 0 || usize::from(s) > self.inputs.len())
        {
            Some(&s) => Err(PatchError::UnknownSource(s)),
            None => Ok(()),
        }
    }

    /// As [`Patch::check_sources`], as a file may hold it: 0 is a channel with no input, silent, and
    /// the others keep their numbers; not all of them. (Only from version 7 on: [`Patch::validate`].)
    pub fn check_sources_saved(&self, sources: &[u16]) -> Result<(), PatchError> {
        let picked: Vec<u16> = sources.iter().copied().filter(|&s| s != 0).collect();
        if sources.len() > MAX_SEND_CHANNELS {
            return Err(PatchError::BadSources);
        }
        self.check_sources(&picked)
    }

    /// A group in 239.69.0.1 to 239.69.255.254 that no send uses and no stream in `announced`
    /// (the groups seen announced on the network) uses, counting on from a place `random`
    /// chose, so it ends even when many are taken. Should every group be taken (more than the
    /// announcements held and the sends allowed can take), the first no send uses.
    pub fn pick_group(
        &self,
        announced: &BTreeSet<Ipv4Addr>,
        random: &mut dyn FnMut() -> u32,
    ) -> Ipv4Addr {
        let start = random() % GROUPS;
        let sends_free = |g: &Ipv4Addr| !self.sends.iter().any(|s| s.group == *g);
        let mut all = (0..GROUPS).map(|k| nth_group(start + k));
        all.clone()
            .find(|g| sends_free(g) && !announced.contains(g))
            .or_else(|| all.find(sends_free))
            .unwrap_or_else(|| nth_group(start))
    }

    /// Adds a send as it is: the id must be `next_id()`, and the uid, session id, group and name
    /// must be ones no other send has.
    pub fn add_send(&mut self, s: SendStream) -> Result<(), PatchError> {
        s.check()?;
        let most = self.profile.sends();
        if self.sends.len() >= most || self.last_id == u32::MAX {
            return Err(PatchError::TooManySends(most));
        }
        let unicast = self.sends.iter().filter(|o| o.is_unicast()).count();
        if s.is_unicast() && unicast >= MAX_UNICAST_SENDS {
            return Err(PatchError::TooManySends(most));
        }
        // A group is one send's; a unicast address may take several sends, each to its own port.
        let same_place =
            |o: &SendStream| o.group == s.group && (!s.is_unicast() || o.port == s.port);
        let clash = self
            .sends
            .iter()
            .any(|o| o.uid == s.uid || o.session_id == s.session_id || same_place(o));
        if s.id <= self.last_id || !is_uid(&s.uid) || s.session_id == 0 || clash {
            return Err(PatchError::BadId(s.id));
        }
        if s.session_id > u64::from(u32::MAX) {
            return Err(PatchError::BadId(s.id));
        }
        self.check_sources(&s.sources)?;
        if self.sends.iter().any(|o| o.name == s.name) {
            return Err(PatchError::DuplicateSendName);
        }
        self.last_id = s.id;
        self.sends.push(s);
        Ok(())
    }

    pub fn remove_send(&mut self, id: u32) -> Result<SendStream, PatchError> {
        let i = self
            .sends
            .iter()
            .position(|s| s.id == id)
            .ok_or(PatchError::UnknownId(id))?;
        Ok(self.sends.remove(i))
    }

    pub fn send(&self, id: u32) -> Option<&SendStream> {
        self.sends.iter().find(|s| s.id == id)
    }

    pub fn send_mut(&mut self, id: u32) -> Option<&mut SendStream> {
        self.sends.iter_mut().find(|s| s.id == id)
    }
}

/// 32 hexadecimal digits.
pub(super) fn is_uid(uid: &str) -> bool {
    uid.len() == 32 && uid.bytes().all(|b| b.is_ascii_hexdigit())
}
