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
//! One app at a time writes in a folder.

use std::collections::VecDeque;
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
/// How many records are held in memory, the newest.
pub const HELD: usize = 1_000;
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

    /// Writes `events`, held already ([`Held`]) and [`Event::cut`].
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
