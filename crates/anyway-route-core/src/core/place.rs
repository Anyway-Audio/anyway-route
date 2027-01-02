// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The place of this computer in the core ([`crate::place`], [`crate::replace`]): taking another's,
//! playing in it or not, and what is said of it. The core asks and decides; the program looks on the
//! network whether another computer is there ([`Core::place_asked`], [`Core::place_looked`]) and starts
//! the engine again once something was written.

use std::net::Ipv4Addr;

use anyway_control_device::model::OcaLongBlob;
use anyway_control_face::numbers::{device_state, limits::PLACE_NUMBER, place_state};
use anyway_control_face::wire::{PlaceEntry, PlaceStateEntry, SetEntry, FORMAT};

use super::*;
use crate::dante::document::Id;
use crate::ident::hex;
use crate::patch::ReadError;
use crate::replace::{in_its_place, Taken};
use crate::store::text_of;

/// What the place is to the core.
#[derive(Debug, Default)]
pub(super) struct Places {
    /// The folder the files are written to; None: nothing may be written there.
    dir: Option<PathBuf>,
    /// Another computer has the place: this one is silent, with this device ID of its own.
    silent: bool,
    asked: Option<Asked>,
    /// Where the other one with this ID is, as last found; empty: none is known.
    other: String,
    /// The last look for another found it there.
    still_answers: bool,
}

/// What a person asked for, and what has to be looked for first.
#[derive(Clone, Debug)]
pub struct Asked {
    /// The device ID to be looked for; None: nothing has to be.
    pub look_for: Option<[u8; 16]>,
    /// Where that computer's sends go: whoever sends there is taken for it.
    pub groups: Vec<(Ipv4Addr, u16)>,
    what: What,
}

#[derive(Clone, Debug)]
enum What {
    Take(Box<Taken>),
    /// This computer plays in its place, or is silent.
    Save(Place),
}

/// Why a place is not taken, or not given up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaceRefused {
    /// The engine's files are fixed (`--pinned`, `--read-only`, or another program holds them).
    Pinned,
    /// This computer plays or sends something, or has that place already.
    InUse(&'static str),
    /// Another look is on its way.
    Looking,
    /// More streams or sends than this engine takes.
    TooMany,
    /// A newer version's patch, or one that does not read.
    Unread(String),
}

impl Core {
    /// The place, as it was last set.
    pub fn place(&self) -> Place {
        self.place
    }

    /// Sets it, for what is announced and answered from now on. Nothing is saved here.
    pub fn set_place(&mut self, place: Place) {
        self.place = place;
    }

    /// Where a place taken is written: the folder of the patch file.
    pub fn keep_places_in(&mut self, dir: PathBuf) {
        self.places.dir = Some(dir);
    }

    /// Another computer plays in this one's place, at `other`: this engine is silent. Its patch is
    /// an empty one that is never saved (the program opened it so).
    pub fn silent_place(&mut self, unix_ms: u64, other: &str) {
        self.places.silent = true;
        self.places.other = other.to_string();
        let detail = match other {
            "" => "it was seen at an earlier start".into(),
            at => entry!(Error, Network, "it answers at {}", line::id(at)),
        };
        let (changes, moved) = self
            .health
            .hold(AlertKind::PlaceTaken, true, unix_ms, detail);
        self.take_held(unix_ms, changes, moved);
        // Opened as pinned, so that nothing is written; nobody asked for that (--pinned).
        let (changes, moved) = self
            .health
            .hold(AlertKind::Pinned, false, unix_ms, "".into());
        self.take_held(unix_ms, changes, moved);
        self.place_states();
    }

    pub fn is_silent_place(&self) -> bool {
        self.places.silent
    }

    /// Its own place, as another computer needs it to take it (GetPlace). None while it is silent:
    /// another has it.
    pub fn own_place(&self) -> Option<PlaceEntry> {
        if self.places.silent || self.identity.aid == [0; 16] {
            return None;
        }
        Some(PlaceEntry {
            format: FORMAT,
            device_id: self.identity.aid,
            number: self.place.number,
            version: env!("CARGO_PKG_VERSION").to_string(),
            patch: OcaLongBlob(text_of(&self.patch).ok()?.into_bytes()),
            labels: OcaLongBlob(self.labels.to_text().into_bytes()),
        })
    }

    /// Whether it plays in its place (GetPlaceState).
    pub fn place_state(&self) -> PlaceStateEntry {
        let p = &self.places;
        PlaceStateEntry {
            device_id: match p.silent {
                true => self.place.device_id,
                false => self.identity.aid,
            },
            number: self.place.number,
            state: match (&p.asked, p.silent) {
                (Some(_), _) => place_state::LOOKS,
                (None, true) => place_state::SILENT,
                (None, false) => place_state::PLAYS,
            },
            other: p.other.clone(),
        }
    }

    /// Takes the place `place.device_id`, whose number is `known` at least, with this patch and these
    /// labels: everything is checked, and the looking begins. An empty patch: a new computer, of that
    /// ID; only of one that is silent.
    pub fn take_place(
        &mut self,
        unix_ms: u64,
        entry: &PlaceEntry,
        known: u64,
    ) -> Result<(), PlaceRefused> {
        self.may_change_place()?;
        let text = |b: &OcaLongBlob| String::from_utf8_lossy(&b.0).into_owned();
        let (patch, labels) = (text(&entry.patch), text(&entry.labels));
        let new = patch.is_empty();
        if !self.places.silent {
            let own = Id(entry.device_id) == Id(self.identity.aid);
            let chained = self.lines().and_then(|l| l.document);
            let chained = chained.is_some_and(|d| d.is_carried_by(Id(self.identity.aid)));
            let why = match &self.patch {
                _ if own => "it has this place",
                _ if new => "it is not silent",
                p if !p.subscriptions.is_empty() => "something is routed on it",
                p if p.sends.len() > 1 => "it has sends of its own",
                _ if chained => "it is an engine of the Dante output blocks",
                _ => "",
            };
            if !why.is_empty() {
                return Err(PlaceRefused::InUse(why));
            }
        }
        // The silent one's patch in memory is empty: its sound device is in its file.
        let file = self.places.silent.then(|| self.file_patch()).flatten();
        let here = file.as_ref().unwrap_or(&self.patch);
        let patch = match new {
            true => None,
            false => Some(in_its_place(&patch, here).map_err(|e| {
                PlaceRefused::Unread(match e {
                    ReadError::Newer(v) => format!("its patch is version {v}"),
                    ReadError::Syntax(why) | ReadError::Contradicts(why) => why,
                })
            })?),
        };
        let profile = self.patch.profile;
        if patch.as_ref().is_some_and(|p| {
            p.subscriptions.len() > profile.subscriptions() || p.sends.len() > profile.sends()
        }) {
            return Err(PlaceRefused::TooMany);
        }
        // Above every number known, and by the clock: a second computer that takes the place from
        // the same file comes after the first.
        let number = (known.max(entry.number) + 1).max(unix_ms / 1000);
        let place = Place {
            device_id: entry.device_id,
            number: if new { 0 } else { number.min(PLACE_NUMBER) },
            ..Place::default()
        };
        let sends = patch.iter().flat_map(|p| &p.sends);
        let groups = sends.filter(|s| s.enabled).map(|s| (s.group, s.port));
        let groups = groups.collect();
        let taken = Taken::new(place, patch.as_ref(), &labels).map_err(PlaceRefused::Unread)?;
        let line = match new {
            true => entry!(Info, Engine, "a new identity is taken"),
            false => entry!(
                Info,
                Engine,
                "the place of {} (device {}) is to be taken: looking for it on the network",
                line::name(patch.as_ref().map_or("", |p| &p.name)),
                line::id(hex(&entry.device_id))
            ),
        };
        self.ask_place(
            unix_ms,
            line,
            Asked {
                look_for: (!new).then_some(entry.device_id),
                groups,
                what: What::Take(Box::new(taken)),
            },
        );
        Ok(())
    }

    /// A person's word: this computer plays in its place (after a look), or is silent (SetPlacePlays).
    /// What it does already is no change.
    pub fn set_place_plays(&mut self, unix_ms: u64, plays: bool) -> Result<(), PlaceRefused> {
        if plays != self.places.silent {
            return Ok(());
        }
        self.may_change_place()?;
        let (was, mut groups) = (self.place, Vec::new());
        let device_id = self.place_state().device_id;
        let (place, line) = if plays {
            let file = self.file_patch();
            let sends = file.iter().flat_map(|p| &p.sends);
            groups.extend(sends.filter(|s| s.enabled).map(|s| (s.group, s.port)));
            let number = (was.number.max(was.seen) + 1).min(PLACE_NUMBER);
            (
                Place {
                    device_id,
                    number,
                    ..Place::default()
                },
                entry!(Info, Engine, "this computer is to play in its place again: looking for the other one on the network"),
            )
        } else {
            let place = Place {
                device_id,
                silent: true,
                ..was
            };
            (
                place,
                entry!(Info, Engine, "this computer is silent from now on"),
            )
        };
        self.ask_place(
            unix_ms,
            line,
            Asked {
                look_for: plays.then_some(device_id),
                groups,
                what: What::Save(place),
            },
        );
        Ok(())
    }

    fn may_change_place(&self) -> Result<(), PlaceRefused> {
        match (&self.places.dir, &self.places.asked) {
            (None, _) => Err(PlaceRefused::Pinned),
            (_, Some(_)) => Err(PlaceRefused::Looking),
            _ => Ok(()),
        }
    }

    /// The patch file's, where the one in memory is not it.
    fn file_patch(&self) -> Option<Patch> {
        let mut store = Store::at(self.store.path().to_path_buf()).with_mode(Mode::Pinned);
        match store.load() {
            crate::store::Loaded::Patch(p) | crate::store::Loaded::Recovered(p, _) => Some(p),
            _ => None,
        }
    }

    fn ask_place(&mut self, unix_ms: u64, line: Line, asked: Asked) {
        self.say(unix_ms, 0, line);
        self.places.still_answers = false;
        if !self.places.silent {
            self.places.other.clear();
        }
        self.places.asked = Some(asked);
        self.place_states();
    }

    /// What is asked for and not done yet, for the program to look.
    pub fn place_asked(&self) -> Option<&Asked> {
        self.places.asked.as_ref()
    }

    /// The program has looked. `found`: where that computer answers or sends; nothing is changed
    /// then. Otherwise what was asked is written. True: the engine is to start again.
    pub fn place_looked(&mut self, unix_ms: u64, found: Option<&str>) -> bool {
        let Some(asked) = self.places.asked.take() else {
            return false;
        };
        let done = match (found, &self.places.dir) {
            (Some(at), _) => {
                self.places.other = at.to_string();
                self.places.still_answers = true;
                let line = entry!(
                    Warn,
                    Engine,
                    "the place is not taken: that computer is still there, at {}; nothing is changed",
                    line::other(at)
                );
                self.say(unix_ms, 0, line);
                false
            }
            (None, None) => false,
            (None, Some(dir)) => {
                let saved = match asked.what {
                    What::Take(t) => t.save(dir),
                    What::Save(p) => p.save(dir),
                };
                if let Err(e) = &saved {
                    let line = entry!(
                        Error,
                        File,
                        "the place is not taken: it could not be saved ({}); nothing is changed",
                        line::other(e)
                    );
                    self.say(unix_ms, 0, line);
                }
                saved.is_ok()
            }
        };
        self.place_states();
        done
    }

    /// Where the devices found say that they have this one's ID: `a.b.c.d:port`, over TCP.
    pub fn twins(&self) -> Vec<String> {
        self.found_as(self.place_state().device_id)
    }

    /// Where the devices found that have this ID are.
    pub fn found_as(&self, id: [u8; 16]) -> Vec<String> {
        let here = self.engines.iter().filter(|e| e.aid == id);
        here.map(|e| e.address.clone())
            .filter(|a| !a.is_empty())
            .collect()
    }

    /// Every set kept, the marks of deleted ones among them.
    pub fn kept_sets(&self) -> Vec<SetEntry> {
        self.takes.sets.all().cloned().collect()
    }

    /// The device states of the place, after the send machine's.
    fn place_states(&mut self) {
        self.face_states = self.all_states();
        self.notices.push(Notice::Device);
    }

    pub(super) fn all_states(&self) -> Vec<FaceDeviceState> {
        let p = &self.places;
        let at = |words: &str| match p.other.as_str() {
            "" => words.to_string(),
            other => format!("{words}: {other}"),
        };
        let mut all = face_states(self.sends.device_states());
        let mut add = |on: bool, code: u16, text: String| {
            if on {
                all.push(FaceDeviceState { code, text });
            }
        };
        let looks = p.asked.as_ref().is_some_and(|a| a.look_for.is_some());
        let text = "looking for the computer whose place is taken".to_string();
        add(looks, device_state::PLACE_LOOKING, text);
        let text = at("place not taken, the other computer still answers");
        add(p.still_answers, device_state::PLACE_OTHER_ANSWERS, text);
        let text = at("silent, another computer has this one's place");
        add(p.silent, device_state::PLACE_TAKEN, text);
        all
    }
}
