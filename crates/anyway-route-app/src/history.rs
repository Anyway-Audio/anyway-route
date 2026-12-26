// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What was seen of the engines, kept on disk: an app that watches must be able to say in the
//! morning what happened at night.
//!
//! - **One line a record**, its CRC-32 first, then JSON. A line that does not agree with its
//!   sum is passed over and the others count: what a stop in the middle of a write left
//!   (the app killed, the power gone, the disk full) costs that record and no other, and the
//!   next record begins on a line of its own.
//! - **A size limit.** Two files, [`FILE`] and [`OLD`], each at most half of it. When the first
//!   is full it takes the second's place by a rename, and the oldest half is gone.
//! - Written through to the disk once per [`History::add`], not per record.
//!
//! - **No engine fills it.** Of what one engine says and does, [`HOURLY`] records of each of two
//!   kinds are kept an hour: its alerts, and its comings and goings. How many more there were is
//!   one line ([`Limit`]). So one that is broken, or means harm, pushes no night out. That an
//!   engine is lost is written by its name all the same, once it lasts a minute.
//!
//! One app at a time writes in a folder.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use serde::{Deserialize, Serialize};

/// The file written to, in the app's folder.
pub const FILE: &str = "history.log";
/// The one before it.
pub const OLD: &str = "history.old.log";
/// The size limit of both together, by default.
pub const LIMIT: u64 = 4 * 1024 * 1024;
/// How many records are held in memory, the newest: a night's, with an engine among them that never
/// stops.
pub const HELD: usize = 4_000;
/// The most bytes of one text kept.
const TEXT_MOST: usize = 512;

/// What happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EventKind {
    /// An engine answered for the first time since the app started.
    Found,
    /// It does not answer any more.
    Lost,
    /// It is connected and does not answer.
    Silent,
    /// All engines went at once: this computer's own connection, it may be.
    AllLost,
    /// It answers again.
    Back,
    /// It is lost and back again and again: its losses are counted, not written, until
    /// [`EventKind::Steady`].
    Unsteady,
    Steady,
    /// Something on it needs attention.
    Attention,
    /// That is over.
    Settled,
    /// Nothing was watched for a time.
    Gap,
    /// It left the list: the list was full, or it was one of many at one address.
    Dropped,
    /// This computer's clock was set: the times before are by another clock.
    ClockSet,
    /// So many records were left out: its engine made too many, or the disk took none.
    LeftOut,
    /// Written by a later version.
    #[serde(other)]
    Other,
}

/// One record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    /// When, in ms since 1970, by this computer's clock.
    pub at: u64,
    /// For [`EventKind::Gap`]: since when; 0 for any other.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub from: u64,
    pub kind: EventKind,
    /// The engine's id as the app knows it; "" for one about no engine.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub engine: String,
    /// Its name then.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// What the app said, or the alert's text.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
}

impl Event {
    /// With no text longer than is kept.
    pub(crate) fn cut(mut self) -> Event {
        cut(&mut self.engine);
        cut(&mut self.name);
        cut(&mut self.text);
        self
    }
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// The most records of one kind of one engine kept in an hour.
pub const HOURLY: usize = 30;
const HOUR: u64 = 3_600_000;
/// How many engines at one address have a count of their own in an hour; those past it share one: a
/// device that says another ID at each connection is not an engine each time. On this computer,
/// where each port may be an engine, more.
const AT_ONE: usize = 4;
const AT_HERE: usize = 64;
/// A loss past the count is written after all once it has lasted this long.
pub const LASTS: u64 = 60_000;

/// Where an engine is, as far as [`Limit`] goes by it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Whose {
    /// Its address, without the port.
    pub device: String,
    /// It is on this computer.
    pub here: bool,
    /// The person added or chose it: it always has a count of its own.
    pub own: bool,
}

/// Keeps one engine from filling the history: see the module.
#[derive(Debug, Default)]
pub struct Limit {
    /// By engine, or by device for all past [`AT_ONE`], and whether alerts are counted.
    hours: BTreeMap<(Counted, bool), Hour>,
    /// The engines at each address that have a count of their own, and since when.
    at: BTreeMap<String, (u64, BTreeSet<String>)>,
    /// By engine: a loss that was left out, and lasts; since when.
    lost: BTreeMap<String, (u64, Event)>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Counted {
    Engine(String),
    Others(String),
}

#[derive(Debug, Default)]
struct Hour {
    since: u64,
    kept: usize,
    out: usize,
    /// The engine and the name of the last one left out.
    engine: String,
    name: String,
}

impl Hour {
    fn line(self, wall: u64) -> Option<Event> {
        (self.out > 0).then(|| Event {
            at: wall,
            from: 0,
            kind: EventKind::LeftOut,
            engine: self.engine,
            name: self.name,
            text: crate::words::left_out(self.out),
        })
    }
}

impl Limit {
    /// Those of `events` that are kept, at `now` (ms, a clock that only goes on) and `wall`; a
    /// line for each hour that is over in which some were not; and each loss that was left out
    /// and has lasted [`LASTS`], as it was then: no engine is gone with no record of its name.
    /// `whose`: of an event's engine. To be asked at every look, with no events too.
    pub fn pass(
        &mut self,
        now: u64,
        wall: u64,
        events: Vec<Event>,
        whose: impl Fn(&Event) -> Whose,
    ) -> Vec<Event> {
        let over = |since: u64| now.saturating_sub(since) >= HOUR;
        let mut kept = Vec::new();
        if self.hours.values().any(|h| over(h.since)) {
            let all = std::mem::take(&mut self.hours);
            for (of, hour) in all {
                match over(hour.since) {
                    true => kept.extend(hour.line(wall)),
                    false => drop(self.hours.insert(of, hour)),
                }
            }
        }
        self.at.retain(|_, (since, _)| !over(*since));
        for e in events {
            if e.engine.is_empty() {
                kept.push(e);
                continue;
            }
            let of = self.counted(now, &e.engine, whose(&e));
            let own = matches!(of, Counted::Engine(_));
            if !matches!(e.kind, EventKind::Lost | EventKind::Dropped) {
                self.lost.remove(&e.engine);
            }
            let alert = matches!(e.kind, EventKind::Attention | EventKind::Settled);
            let hour = self.hours.entry((of, alert)).or_insert_with(|| Hour {
                since: now,
                ..Hour::default()
            });
            if hour.kept < HOURLY {
                hour.kept += 1;
                kept.push(e);
                continue;
            }
            hour.out += 1;
            (hour.engine, hour.name) = (e.engine.clone(), e.name.clone());
            if own && e.kind == EventKind::Lost {
                self.lost.insert(e.engine.clone(), (now, e));
            }
        }
        let lasts = |since: u64| now.saturating_sub(since) >= LASTS;
        if self.lost.values().any(|(since, _)| lasts(*since)) {
            let (due, on) = std::mem::take(&mut self.lost)
                .into_iter()
                .partition(|(_, (since, _))| lasts(*since));
            self.lost = on;
            self.write_lost(due, &mut kept);
        }
        kept
    }

    /// What `engine` is counted under.
    fn counted(&mut self, now: u64, engine: &str, whose: Whose) -> Counted {
        let (_, own) = self
            .at
            .entry(whose.device.clone())
            .or_insert_with(|| (now, BTreeSet::new()));
        let most = if whose.here { AT_HERE } else { AT_ONE };
        if whose.own || own.contains(engine) {
            return Counted::Engine(engine.to_string());
        }
        if own.len() >= most {
            return Counted::Others(whose.device);
        }
        own.insert(engine.to_string());
        Counted::Engine(engine.to_string())
    }

    fn write_lost(&mut self, all: BTreeMap<String, (u64, Event)>, kept: &mut Vec<Event>) {
        for (engine, (_, e)) in all {
            // Not among those left out any more.
            if let Some(h) = self.hours.get_mut(&(Counted::Engine(engine), false)) {
                h.out = h.out.saturating_sub(1);
            }
            kept.push(e);
        }
    }

    /// The app ends: the losses left out that last, and the lines of all hours that are not over.
    pub fn rest(&mut self, wall: u64) -> Vec<Event> {
        let mut kept = Vec::new();
        let lost = std::mem::take(&mut self.lost);
        self.write_lost(lost, &mut kept);
        let all = std::mem::take(&mut self.hours).into_values();
        kept.extend(all.filter_map(|h| h.line(wall)));
        kept
    }
}

/// The newest records, to be read while others are written: a read never waits for the disk.
#[derive(Clone, Default)]
pub struct Held(Arc<Mutex<VecDeque<Event>>>);

impl Held {
    /// The newest `most`, the newest first, of those held ([`HELD`]).
    pub fn newest(&self, most: usize) -> Vec<Event> {
        let held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        held.iter().rev().take(most).cloned().collect()
    }

    pub(crate) fn add(&self, e: Event) {
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if held.len() >= HELD {
            held.pop_front();
        }
        held.push_back(e);
    }
}

/// The history of one app.
pub struct History {
    dir: PathBuf,
    /// The most bytes of one file.
    half: u64,
    file: Option<File>,
    size: u64,
    /// What was written last may not end its line.
    torn: bool,
    held: Held,
    trouble: Option<String>,
}

/// CRC-32 (IEEE 802.3).
fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |crc, b| {
        (0..8).fold(crc ^ u32::from(*b), |c, _| {
            (c >> 1) ^ (0xedb8_8320 & (c & 1).wrapping_neg())
        })
    })
}

fn line_of(e: &Event) -> String {
    let json = serde_json::to_string(e).unwrap_or_default();
    format!("{:08x} {json}\n", crc32(json.as_bytes()))
}

fn read_line(line: &[u8]) -> Option<Event> {
    let (sum, json) = (line.get(..8)?, line.get(9..)?);
    let sum = u32::from_str_radix(std::str::from_utf8(sum).ok()?, 16).ok()?;
    (line[8] == b' ' && sum == crc32(json)).then(|| serde_json::from_slice(json).ok())?
}

/// `text` cut to [`TEXT_MOST`] bytes, at a character.
fn cut(text: &mut String) {
    if text.len() > TEXT_MOST {
        let end = (0..=TEXT_MOST).rev().find(|i| text.is_char_boundary(*i));
        text.truncate(end.unwrap_or(0));
    }
}

impl History {
    /// The history in `dir`, at most `limit` bytes of it on disk. Never fails: what cannot be
    /// read is not there, and [`History::trouble`] says what cannot be written.
    pub fn open(dir: &Path, limit: u64) -> History {
        let mut h = History {
            dir: dir.to_path_buf(),
            half: (limit / 2).max(1),
            file: None,
            size: 0,
            torn: false,
            held: Held::default(),
            trouble: None,
        };
        for name in [OLD, FILE] {
            let mut bytes = Vec::new();
            // One line past the limit at most is there: more was not written by this.
            let most = h.half + 64 * 1024;
            let read = File::open(dir.join(name)).and_then(|mut f| {
                let len = f.metadata()?.len();
                if len > most {
                    f.seek(SeekFrom::Start(len - most))?;
                }
                f.take(most).read_to_end(&mut bytes)
            });
            if let Err(e) = read {
                if e.kind() != std::io::ErrorKind::NotFound {
                    h.trouble = Some(e.to_string());
                }
            }
            for line in bytes.split(|b| *b == b'\n') {
                if let Some(e) = read_line(line) {
                    h.held.add(e);
                }
            }
        }
        h.reopen();
        h
    }

    /// Opens the file to write on at its end.
    fn reopen(&mut self) {
        let path = self.dir.join(FILE);
        let mut options = OpenOptions::new();
        options.read(true).append(true).create(true);
        let opened = crate::files::private(&mut options)
            .open(path)
            .and_then(|mut f| {
                let size = f.metadata()?.len();
                let mut last = *b"\n";
                if size > 0 {
                    f.seek(SeekFrom::End(-1))?;
                    f.read_exact(&mut last)?;
                }
                Ok((f, size, last[0] != b'\n'))
            });
        match opened {
            Ok((f, size, torn)) => (self.file, self.size, self.torn) = (Some(f), size, torn),
            Err(e) => {
                self.file = None;
                self.trouble = Some(e.to_string());
            }
        }
    }

    /// Adds `events`, the oldest first, and writes them through to the disk.
    pub fn add(&mut self, events: Vec<Event>) {
        if events.is_empty() {
            return;
        }
        let events: Vec<Event> = events.into_iter().map(Event::cut).collect();
        events.iter().for_each(|e| self.held.add(e.clone()));
        self.write_out(&events);
    }

    /// Writes `events`, held already ([`Held`]) and [`Event::cut`]; none: tries the disk again.
    pub(crate) fn write_out(&mut self, events: &[Event]) {
        let lines: Vec<String> = events.iter().map(line_of).collect();
        self.trouble = self.write(&lines).err().map(|e| e.to_string());
        if self.trouble.is_some() {
            // Opened anew at the next: the disk may have been away.
            self.file = None;
        }
    }

    fn write(&mut self, lines: &[String]) -> std::io::Result<()> {
        if self.file.is_none() {
            self.reopen();
        }
        let gone = || std::io::Error::other("the history cannot be opened");
        let mut out = Vec::new();
        for line in lines {
            let there = self.size + out.len() as u64;
            if there > 0 && there + line.len() as u64 > self.half {
                self.put(&out)?;
                out.clear();
                self.turn()?;
            }
            out.extend_from_slice(line.as_bytes());
        }
        self.put(&out)?;
        self.file.as_ref().ok_or_else(gone)?.sync_data()
    }

    fn put(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        let gone = || std::io::Error::other("the history cannot be opened");
        let file = self.file.as_mut().ok_or_else(gone)?;
        if std::mem::replace(&mut self.torn, true) {
            file.write_all(b"\n")?;
            self.size += 1;
        }
        file.write_all(bytes)?;
        self.size += bytes.len() as u64;
        self.torn = false;
        Ok(())
    }

    /// The file is full: it takes the older one's place.
    fn turn(&mut self) -> std::io::Result<()> {
        if let Some(f) = self.file.take() {
            f.sync_data()?;
        }
        std::fs::rename(self.dir.join(FILE), self.dir.join(OLD))?;
        self.reopen();
        Ok(())
    }

    /// The newest `most`, the newest first, of those held ([`HELD`]).
    pub fn newest(&self, most: usize) -> Vec<Event> {
        self.held.newest(most)
    }

    /// What is held, to be read from another thread.
    pub fn held(&self) -> Held {
        self.held.clone()
    }

    /// Why what was added last is not on the disk; None when it is.
    pub fn trouble(&self) -> Option<&str> {
        self.trouble.as_deref()
    }

    /// The files to give away, the older first.
    pub fn files(&self) -> Vec<PathBuf> {
        let both = [OLD, FILE].map(|n| self.dir.join(n));
        both.into_iter().filter(|p| p.exists()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);

    impl Dir {
        fn new(tag: &str) -> Dir {
            let d =
                std::env::temp_dir().join(format!("anyway-history-{}-{tag}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Dir(d)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn event(n: u64) -> Event {
        Event {
            at: n,
            from: 0,
            kind: EventKind::Lost,
            engine: format!("{n:032x}"),
            name: "Stagebox \"A\"\nü".into(),
            text: "does not answer".into(),
        }
    }

    fn at(h: &History) -> Vec<u64> {
        h.newest(usize::MAX).iter().map(|e| e.at).collect()
    }

    #[test]
    fn the_sum_is_crc_32() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    }

    #[test]
    fn what_was_added_is_there_after_a_restart_newest_first() {
        let dir = Dir::new("restart");
        let mut h = History::open(&dir.0, LIMIT);
        h.add(vec![event(1), event(2)]);
        h.add(vec![event(3)]);
        drop(h);
        let h = History::open(&dir.0, LIMIT);
        assert_eq!(at(&h), [3, 2, 1]);
        assert_eq!(h.newest(1), [event(3)]);
        assert_eq!(h.trouble(), None);
    }

    /// A stop at any byte of the last record: every one before it is there, and one added after
    /// is too.
    #[test]
    fn a_write_cut_anywhere_costs_that_record_alone() {
        let dir = Dir::new("cut");
        let mut h = History::open(&dir.0, LIMIT);
        h.add(vec![event(1), event(2)]);
        let whole = h.size;
        h.add(vec![event(3)]);
        drop(h);
        let bytes = std::fs::read(dir.0.join(FILE)).unwrap();
        for end in whole as usize..bytes.len() {
            std::fs::write(dir.0.join(FILE), &bytes[..end]).unwrap();
            let mut h = History::open(&dir.0, LIMIT);
            // Its line whole but for its end: the record is.
            let kept: &[u64] = if end == bytes.len() - 1 {
                &[3, 2, 1]
            } else {
                &[2, 1]
            };
            assert_eq!(at(&h), kept, "cut at {end}");
            h.add(vec![event(4)]);
            drop(h);
            let h = History::open(&dir.0, LIMIT);
            assert_eq!(at(&h)[0], 4, "cut at {end}");
            assert_eq!(at(&h)[1..], *kept, "cut at {end}");
        }
    }

    #[test]
    fn a_damaged_line_is_passed_over() {
        let dir = Dir::new("damage");
        let mut h = History::open(&dir.0, LIMIT);
        h.add(vec![event(1), event(2), event(3)]);
        drop(h);
        let mut bytes = std::fs::read(dir.0.join(FILE)).unwrap();
        let middle = bytes.len() / 2;
        bytes[middle] ^= 1;
        std::fs::write(dir.0.join(FILE), &bytes).unwrap();
        assert_eq!(at(&History::open(&dir.0, LIMIT)), [3, 1]);
        // Zeros at the end, as some file systems leave after a loss of power.
        bytes[middle] ^= 1;
        bytes.extend([0; 100]);
        std::fs::write(dir.0.join(FILE), &bytes).unwrap();
        let mut h = History::open(&dir.0, LIMIT);
        h.add(vec![event(4)]);
        drop(h);
        assert_eq!(at(&History::open(&dir.0, LIMIT)), [4, 3, 2, 1]);
    }

    #[test]
    fn it_never_grows_past_its_limit_and_keeps_the_newest() {
        let dir = Dir::new("limit");
        let limit = 8 * 1024;
        let mut h = History::open(&dir.0, limit);
        for n in 1..=500 {
            h.add(vec![event(n)]);
            let there: u64 = h
                .files()
                .iter()
                .map(|p| std::fs::metadata(p).unwrap().len())
                .sum();
            assert!(there <= limit, "{there} after {n}");
        }
        drop(h);
        let kept = at(&History::open(&dir.0, limit));
        assert_eq!(kept[0], 500);
        assert!(kept.len() > 20, "{}", kept.len());
        assert!(kept.windows(2).all(|w| w[0] == w[1] + 1), "no hole");
    }

    /// A name of 65,000 bytes that is part of an engine's id (review r7) costs no night.
    #[test]
    fn no_field_is_longer_than_it_may_be() {
        let dir = Dir::new("long");
        let mut h = History::open(&dir.0, LIMIT);
        h.add(vec![event(1)]);
        for n in 2..=60 {
            let long = "\u{1}".repeat(65_000);
            let (engine, name, text) = (format!("at x {long}"), long.clone(), long);
            h.add(vec![Event {
                engine,
                name,
                text,
                ..event(n)
            }]);
        }
        drop(h);
        assert_eq!(at(&History::open(&dir.0, LIMIT)).last(), Some(&1));
    }

    fn whose(device: &str) -> Whose {
        Whose {
            device: device.into(),
            here: false,
            own: false,
        }
    }

    /// Review n3: 64 alerts, others every 3.5 s, for 8 hours, by one that is another engine each
    /// time: the night before is there, and what was left out is said once an hour.
    #[test]
    fn a_device_that_never_stops_flushes_no_night() {
        let dir = Dir::new("flood");
        let mut h = History::open(&dir.0, LIMIT);
        h.add(vec![event(1)]);
        let (mut limit, mut lines) = (Limit::default(), 0);
        for t in (0..8 * HOUR).step_by(3_500) {
            let one = |n: u64, kind| Event {
                kind,
                engine: format!("at 192.0.2.66:{n} {t}"),
                text: "x".repeat(480),
                ..event(1_000 + t)
            };
            let alerts = (0..64).map(|n| one(n, EventKind::Attention));
            let all = alerts.chain([one(1, EventKind::Lost)]).collect();
            let kept = limit.pass(t, 1_000 + t, all, |_| whose("192.0.2.66"));
            lines += kept.iter().filter(|e| e.kind == EventKind::LeftOut).count();
            h.add(kept);
        }
        lines += limit.rest(1).len();
        assert!((8..=2 * 8 * (AT_ONE + 1)).contains(&lines), "{lines}");
        assert_eq!(at(&h).last(), Some(&1), "held");
        drop(h);
        assert_eq!(at(&History::open(&dir.0, LIMIT)).last(), Some(&1));
    }

    /// Whatever its alerts, that it was lost is kept; and each engine has its own count, on one
    /// computer too.
    #[test]
    fn alerts_never_push_a_loss_out_and_each_engine_has_its_own_count() {
        let mut limit = Limit::default();
        let of = |kind, engine: &str| Event {
            kind,
            engine: engine.into(),
            ..event(5)
        };
        let here = |_: &Event| Whose {
            here: true,
            ..whose("here")
        };
        let flood = (0..500).map(|_| of(EventKind::Attention, "a")).collect();
        assert_eq!(limit.pass(0, 5, flood, here).len(), HOURLY);
        let rest: Vec<Event> = [EventKind::Attention, EventKind::Lost]
            .into_iter()
            .flat_map(|kind| ["b", "c", "d", "e", "f"].map(|e| of(kind, e)))
            .chain([of(EventKind::Lost, "a")])
            .collect();
        assert_eq!(limit.pass(1, 5, rest.clone(), here), rest);
        let said = limit.pass(HOUR, 9, vec![], here);
        assert_eq!(said.len(), 1);
        assert_eq!(said[0].text, crate::words::left_out(470));
        assert_eq!(limit.pass(HOUR + 1, 9, vec![], here), []);
    }

    /// It comes and goes until its count is used up, and then it goes for good: that is written, as
    /// it was. A short one is only counted.
    #[test]
    fn a_loss_that_lasts_is_always_written_by_name() {
        let mut limit = Limit::default();
        let of = |kind, at: u64| Event {
            kind,
            engine: "a".into(),
            ..event(at)
        };
        let whose = |_: &Event| whose("192.0.2.10");
        for n in 0..100 {
            let kind = [EventKind::Lost, EventKind::Back][n as usize % 2];
            let kept = limit.pass(n * 1_000, n, vec![of(kind, n)], whose);
            assert_eq!(kept.len(), usize::from(n < 30), "{n}");
        }
        let lost = of(EventKind::Lost, 777);
        assert_eq!(limit.pass(100_000, 777, vec![lost.clone()], whose), []);
        assert_eq!(limit.pass(100_000 + LASTS - 1, 800, vec![], whose), []);
        let kept = limit.pass(100_000 + LASTS, 801, vec![], whose);
        assert_eq!(kept, [lost]);
        assert_eq!(limit.pass(100_000 + 2 * LASTS, 802, vec![], whose), []);
        assert_eq!(limit.rest(9)[0].text, crate::words::left_out(70));
        // One that is gone as the app ends too.
        let again = of(EventKind::Lost, 900);
        let mut all: Vec<Event> = (0..30).map(|n| of(EventKind::Back, n)).collect();
        all.push(again.clone());
        assert_eq!(limit.pass(200_000, 900, all, whose).len(), 30);
        assert_eq!(limit.rest(9), [again]);
    }

    /// Past the engines at one address that count each, one the person added counts still.
    #[test]
    fn the_persons_own_count_whoever_else_is_at_their_address() {
        let mut limit = Limit::default();
        let of = |engine: String| Event { engine, ..event(5) };
        let all = (0..1_000).map(|n| of(format!("x{n}"))).collect();
        assert_eq!(
            limit.pass(0, 5, all, |_| whose("192.0.2.66")).len(),
            AT_ONE + HOURLY
        );
        let desk = vec![of("desk".into())];
        let own = |_: &Event| Whose {
            own: true,
            ..whose("192.0.2.66")
        };
        assert_eq!(limit.pass(1, 5, desk.clone(), own), desk);
    }

    #[test]
    fn a_batch_larger_than_a_file_is_within_the_limit_too() {
        let dir = Dir::new("batch");
        let mut h = History::open(&dir.0, 4 * 1024);
        h.add((1..=300).map(event).collect());
        let there: u64 = h
            .files()
            .iter()
            .map(|p| std::fs::metadata(p).unwrap().len())
            .sum();
        assert!(there <= 4 * 1024, "{there}");
        assert_eq!(h.trouble(), None);
    }

    #[test]
    fn a_folder_that_cannot_be_written_is_said_and_costs_nothing_shown() {
        let dir = Dir::new("gone");
        let file = dir.0.join("a file");
        std::fs::write(&file, "").unwrap();
        let mut h = History::open(&file, LIMIT);
        h.add(vec![event(1)]);
        assert!(h.trouble().is_some());
        assert_eq!(at(&h), [1]);
    }

    #[test]
    fn a_later_versions_record_is_read() {
        let json = r#"{"at":5,"kind":"somethingNew","more":1}"#;
        let line = format!("{:08x} {json}", crc32(json.as_bytes()));
        assert_eq!(read_line(line.as_bytes()).unwrap().kind, EventKind::Other);
    }

    /// Killed in the middle of writing, really: a child writes as fast as it can and is killed.
    #[cfg(unix)]
    #[test]
    fn killed_while_it_writes_it_keeps_all_that_was_done() {
        const DIR: &str = "ANYWAY_HISTORY_KILLED";
        if let Some(dir) = std::env::var_os(DIR) {
            let mut h = History::open(Path::new(&dir), 64 * 1024);
            for n in 1..u64::MAX {
                h.add(vec![event(n)]);
                println!("{n}");
            }
        }
        let dir = Dir::new("killed");
        for round in 0..5 {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "--nocapture"])
                .arg("history::tests::killed_while_it_writes_it_keeps_all_that_was_done")
                .env(DIR, &dir.0)
                .stdout(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            std::thread::sleep(std::time::Duration::from_millis(150 + 37 * round));
            child.kill().unwrap();
            let out = child.wait_with_output().unwrap();
            let out = String::from_utf8_lossy(&out.stdout).into_owned();
            // The last whole line said: that one was added.
            let said = out[..out.rfind('\n').unwrap_or(0)].lines();
            let done: u64 = said.filter_map(|l| l.parse().ok()).next_back().unwrap();
            let kept = at(&History::open(&dir.0, 64 * 1024));
            assert!(kept[0] == done || kept[0] == done + 1, "{} {done}", kept[0]);
        }
    }
}
