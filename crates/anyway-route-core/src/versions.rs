// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Whether there is a newer version: when this engine asks for it, what the engines tell each
//! other of it, and the one switch of a system. Nothing here asks (the program does, with the
//! system's `curl`), and nothing is ever downloaded or installed.
//!
//! **Who asks.** One engine of a system, once a day. Each announces the newest version it knows
//! and the day of that answer, and takes a newer day from any other. It asks itself only when a
//! day has passed since the last news, and its turn has come: [`TURN_MS`] later for each engine
//! that asks and whose device ID stands before its own. So the first asks, the others hear the
//! answer, and the second asks only where the first is gone or got none. An engine asks at most
//! once in [`DAY_MS`], with or without an answer, also over a restart of the program.
//!
//! **The day is the site's own**, from its answer: a computer whose clock is wrong changes nothing
//! for the others.
//!
//! **The switch** has a number that goes up with each change. The higher number holds; of two
//! alike that differ, off. It is kept beside the patch file, in [`VERSIONS_FILE`].

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::ident::{hex, read_hex};
use crate::sets::read_most;
use crate::store::{check_checksum, checksum_line, sync_folder, write_whole};
use crate::view::version::compare;

pub const VERSIONS_FILE: &str = "versions";
const FORMAT: u32 = 1;
const MAX_FILE_BYTES: usize = 16 * 1024;

/// How long news stays news, and the least time between two questions of one engine.
pub const DAY_MS: u64 = 86_400_000;
/// Nothing is asked sooner after the start.
pub const FIRST_MS: u64 = 600_000;
/// How long each engine waits for each that stands before it.
pub const TURN_MS: u64 = 600_000;
/// The highest number of the switch taken from another: one that is mad cannot end the counting.
const MOST_CHANGES: u32 = 1_000_000;
const MOST_VERSION: usize = 40;

/// The newest version, as the site answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Newest {
    pub version: String,
    /// Days since 1970-01-01, by the site's clock.
    pub day: u32,
    /// The device ID of the engine that asked.
    pub by: [u8; 16],
}

/// The system's switch "Look for new versions".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Switch {
    pub on: bool,
    /// How often it was changed.
    pub changes: u32,
}

impl Default for Switch {
    fn default() -> Switch {
        Switch {
            on: true,
            changes: 0,
        }
    }
}

/// What an engine announces of all this.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Word {
    pub switch: Switch,
    /// Whether it would ask, were the switch on.
    pub asks: bool,
    pub newest: Option<Newest>,
}

/// The TXT keys of a [`Word`].
pub const LOOK_KEY: &str = "look";
pub const NEWEST_KEY: &str = "newest";

impl Word {
    /// As the announcement's TXT strings: `look=1,3,1` (on, changes, asks) and
    /// `newest=0.1.0-beta.6,20820,<device ID>`.
    pub fn strings(&self) -> Vec<String> {
        let (on, asks) = (u8::from(self.switch.on), u8::from(self.asks));
        let mut all = vec![format!("{LOOK_KEY}={on},{},{asks}", self.switch.changes)];
        if let Some(n) = &self.newest {
            all.push(format!(
                "{NEWEST_KEY}={},{},{}",
                n.version,
                n.day,
                hex(&n.by)
            ));
        }
        all
    }

    /// The values of the two keys; None: this engine says nothing of it (an older version), or
    /// nothing that can be read.
    pub fn read(look: &str, newest: Option<&str>) -> Option<Word> {
        let bit = |t: &str| match t {
            "0" => Some(false),
            "1" => Some(true),
            _ => None,
        };
        let mut f = look.split(',');
        let switch = Switch {
            on: bit(f.next()?)?,
            changes: f.next()?.parse().ok().filter(|n| *n <= MOST_CHANGES)?,
        };
        let asks = bit(f.next()?)?;
        let newest = newest.and_then(|text| {
            let mut f = text.split(',');
            Some(Newest {
                version: f.next().filter(|v| is_version(v))?.into(),
                day: f.next()?.parse().ok()?,
                by: read_hex(f.next()?)?,
            })
        });
        Some(Word {
            switch,
            asks,
            newest,
        })
    }
}

pub fn is_version(text: &str) -> bool {
    text.len() <= MOST_VERSION
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b))
        && compare(text, text).is_some()
}

/// Whether this engine asks, and why not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Asks {
    Yes,
    /// `--no-version-check`.
    SetOnComputer,
    /// There is no `curl` here.
    NoCurl,
    /// Not built by our release process, or run as a test.
    #[default]
    NoRelease,
}

impl Asks {
    /// The word a controller reads.
    fn word(self) -> &'static str {
        match self {
            Asks::Yes => "yes",
            Asks::SetOnComputer => "set",
            Asks::NoCurl => "curl",
            Asks::NoRelease => "build",
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Text {
    format: u32,
    look: bool,
    changes: u32,
    /// When this engine last asked, and last had news, in Unix seconds of its own clock; 0: never.
    asked: u64,
    heard: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    newest: Option<TextNewest>,
}

#[derive(Serialize, Deserialize)]
struct TextNewest {
    version: String,
    day: u32,
    by: String,
}

/// All of it, for one engine.
#[derive(Debug, Default)]
pub struct Versions {
    asks: Asks,
    switch: Switch,
    newest: Option<Newest>,
    /// The earliest next question by what was last asked and heard, before turns: in the engine's
    /// own time.
    not_before: u64,
    /// The same, by this engine's own last question: no turn is added.
    not_again_before: u64,
    /// This computer's clock at the last question and the last news, for the file.
    asked: u64,
    heard: u64,
    /// The day of the site by this engine's own question, and when that was.
    sure: Option<(u32, u64)>,
    /// How many engines stand before this one.
    before: u64,
    /// The folder of the file; None: nothing is written.
    dir: Option<PathBuf>,
    pinned: bool,
    /// How to update this computer, for a person to type.
    how: String,
}

impl Versions {
    /// At the start of an engine, at `now_ms` of its own time and `unix_s` of the computer's.
    /// `dir`: the folder of the patch file, None where nothing may be written. A file that cannot
    /// be read counts as none: what is lost is the switch, which another engine tells again.
    pub fn start(
        asks: Asks,
        dir: Option<&Path>,
        pinned: bool,
        how: String,
        now_ms: u64,
        unix_s: u64,
    ) -> Versions {
        let mut all = Versions {
            asks,
            dir: dir.map(Path::to_path_buf),
            pinned,
            how,
            not_before: now_ms + FIRST_MS,
            ..Versions::default()
        };
        let Some(text) = dir.and_then(load) else {
            return all;
        };
        all.switch = Switch {
            on: text.look,
            changes: text.changes.min(MOST_CHANGES),
        };
        all.newest = text.newest.and_then(|n| {
            Some(Newest {
                version: Some(n.version).filter(|v| is_version(v))?,
                day: n.day,
                by: read_hex(&n.by)?,
            })
        });
        // What is left of a day since then. A clock that stands before it was wrong then or is
        // now: the whole day.
        let left = |then: u64| match then {
            0 => 0,
            then => (DAY_MS / 1000).saturating_sub(unix_s.saturating_sub(then)) * 1000,
        };
        (all.asked, all.heard) = (text.asked, text.heard);
        all.not_before = all.not_before.max(now_ms + left(text.heard));
        all.not_again_before = now_ms + left(text.asked);
        all
    }

    pub fn switch(&self) -> Switch {
        self.switch
    }

    pub fn newest(&self) -> Option<&Newest> {
        self.newest.as_ref()
    }

    pub fn word(&self) -> Word {
        Word {
            switch: self.switch,
            asks: self.asks == Asks::Yes,
            newest: self.newest.clone(),
        }
    }

    /// `curl` came or went.
    pub fn set_asks(&mut self, asks: Asks) {
        self.asks = asks;
    }

    /// What the engines found say, with their device IDs; `own` is this one's. Called whether or
    /// not anything changed.
    pub fn hear(&mut self, own: [u8; 16], others: &[([u8; 16], Word)], now_ms: u64, unix_s: u64) {
        let first = |(id, w): &&([u8; 16], Word)| w.asks && *id < own;
        self.before = others.iter().filter(first).count() as u64;
        let mut changed = false;
        for (_, w) in others {
            let (theirs, ours) = (w.switch, self.switch);
            if theirs.changes > ours.changes
                || (theirs.changes == ours.changes && ours.on && !theirs.on)
            {
                self.switch = theirs;
                changed = true;
            }
            let Some(n) = w.newest.as_ref().filter(|n| self.may_be(n.day, now_ms)) else {
                continue;
            };
            let known = self.newest.as_ref();
            let day = known.map_or(0, |k| k.day);
            let later = known.is_none_or(|k| {
                compare(&n.version, &k.version) == Some(std::cmp::Ordering::Greater)
            });
            if n.day > day {
                self.heard = unix_s;
                self.not_before = self.not_before.max(now_ms + DAY_MS);
            } else if n.day < day || !later {
                continue;
            }
            self.newest = Some(n.clone());
            changed = true;
        }
        if changed {
            self.save();
        }
    }

    /// Whether another's day can be: not later than the site's by this engine's own question and
    /// the time since.
    fn may_be(&self, day: u32, now_ms: u64) -> bool {
        self.sure.is_none_or(|(sure, at)| {
            let since = now_ms.saturating_sub(at) / DAY_MS;
            u64::from(day) <= u64::from(sure) + since + 1
        })
    }

    /// Whether to ask now. True is said once: it counts as asked, and is written down before.
    pub fn due(&mut self, now_ms: u64, unix_s: u64) -> bool {
        let turn = self.not_before + TURN_MS * self.before;
        if self.asks != Asks::Yes || !self.switch.on || now_ms < turn.max(self.not_again_before) {
            return false;
        }
        self.not_again_before = now_ms + DAY_MS;
        self.asked = unix_s;
        self.save();
        true
    }

    /// The site's answer. It holds whatever was heard.
    pub fn answered(&mut self, answer: Newest, now_ms: u64, unix_s: u64) {
        self.sure = Some((answer.day, now_ms));
        self.newest = Some(answer);
        self.heard = unix_s;
        self.not_before = now_ms + DAY_MS;
        self.save();
    }

    /// A person's press. False: refused, as every change is on a pinned engine.
    pub fn set(&mut self, on: bool) -> bool {
        if self.pinned {
            return false;
        }
        if on != self.switch.on {
            self.switch = Switch {
                on,
                changes: (self.switch.changes + 1).min(MOST_CHANGES),
            };
            self.save();
        }
        true
    }

    /// What a controller reads, a line for each fact: `look`, `asks`, `newest`, `day`, `by` and
    /// `update`. `name` gives the name of a device by its ID.
    pub fn facts(&self, name: impl Fn(&[u8; 16]) -> Option<String>) -> String {
        let on = if self.switch.on { "on" } else { "off" };
        let mut all = format!("look={on}\nasks={}", self.asks.word());
        if let Some(n) = &self.newest {
            all += &format!("\nnewest={}\nday={}", n.version, n.day);
            if let Some(by) = name(&n.by) {
                all += &format!("\nby={}", by.replace(['\n', '\r'], " "));
            }
        }
        if !self.how.is_empty() {
            all += &format!("\nupdate={}", self.how);
        }
        all
    }

    /// Best effort: without the file, a restart asks sooner and the switch is the others'.
    fn save(&self) {
        let Some(dir) = &self.dir else { return };
        let text = Text {
            format: FORMAT,
            look: self.switch.on,
            changes: self.switch.changes,
            asked: self.asked,
            heard: self.heard,
            newest: self.newest.as_ref().map(|n| TextNewest {
                version: n.version.clone(),
                day: n.day,
                by: hex(&n.by),
            }),
        };
        let mut text = toml::to_string(&text).unwrap_or_default();
        text.push_str(&checksum_line(&text));
        let file = dir.join(VERSIONS_FILE);
        if write_whole(&file, text.as_bytes()).is_ok() {
            sync_folder(&file);
        }
    }
}

fn load(dir: &Path) -> Option<Text> {
    let read = || -> io::Result<Vec<u8>> { read_most(&dir.join(VERSIONS_FILE), MAX_FILE_BYTES) };
    let text = String::from_utf8(read().ok()?).ok()?;
    check_checksum(&text).ok()?;
    toml::from_str(&text)
        .ok()
        .filter(|t: &Text| t.format == FORMAT)
}

#[cfg(test)]
mod tests;
