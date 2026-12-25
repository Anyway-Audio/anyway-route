// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The streams last listed, kept in the core's state for the next start: shown, as stale, until
//! an engine is read or SAP heard, so a phone that starts where nothing answers yet still shows
//! what was there. One stream a line: id, name, origin, format and channels, by tabs.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyway_route::core::view::{self as model, StreamRow};

/// The file in the core's state directory.
pub const FILE: &str = "streams-last.tsv";

/// The most kept.
pub const MOST: usize = 512;

pub struct StreamCache {
    file: std::sync::Arc<crate::files::Kept>,
    /// The write under way, off the caller's thread (the screens list streams on theirs).
    writing: Mutex<Option<std::thread::JoinHandle<()>>>,
    /// What the file holds, as written last.
    rows: Mutex<Vec<StreamRow>>,
}

/// A field with no tab or line break in it.
fn field(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c == '\t' || c == '\n' || c == '\r' {
                ' '
            } else {
                c
            }
        })
        .collect()
}

impl StreamCache {
    pub fn load(path: PathBuf) -> StreamCache {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let rows = text
            .lines()
            .filter_map(|line| {
                let f: Vec<&str> = line.split('\t').collect();
                let [id, name, origin, format, channels] = f.as_slice() else {
                    return None;
                };
                Some(StreamRow {
                    id: (*id).to_string(),
                    name: (*name).to_string(),
                    display_name: model::display_name(name),
                    origin: (*origin).to_string(),
                    format: (*format).to_string(),
                    channels: channels.parse().ok()?,
                    stale: true,
                    off: false,
                })
            })
            .filter(|r| !r.id.is_empty())
            .take(MOST)
            .collect();
        StreamCache {
            file: std::sync::Arc::new(crate::files::Kept::new(path)),
            writing: Mutex::new(None),
            rows: Mutex::new(rows),
        }
    }

    /// The rows kept, each stale.
    pub fn stale(&self) -> Vec<StreamRow> {
        self.rows
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Waits for the last write (for tests).
    pub fn settle(&self) {
        let t = self
            .writing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(t) = t {
            let _ = t.join();
        }
    }

    /// Keeps `rows` (seen now) for the next start, less those stale (no longer sent); written
    /// only when they differ from what is kept, on a thread of its own.
    pub fn keep(&self, rows: &[StreamRow]) {
        let kept: Vec<StreamRow> = rows
            .iter()
            .filter(|r| !r.stale)
            .take(MOST)
            .map(|r| StreamRow {
                stale: true,
                off: false,
                ..r.clone()
            })
            .collect();
        let mut held = self
            .rows
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *held == kept {
            return;
        }
        let text: String = kept
            .iter()
            .map(|r| {
                format!(
                    "{}\t{}\t{}\t{}\t{}\n",
                    field(&r.id),
                    field(&r.name),
                    field(&r.origin),
                    field(&r.format),
                    r.channels
                )
            })
            .collect();
        let (file, number) = (self.file.clone(), self.file.number());
        let thread = std::thread::Builder::new()
            .name("mobile-streams-file".into())
            .spawn(move || file.write(number, &text))
            .ok();
        *self
            .writing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = thread;
        *held = kept;
    }
}

/// How long a stream no longer sent stays listed, stale, before it goes.
pub const GONE_AFTER: Duration = Duration::from_secs(30);

/// The streams listed stale (no longer sent), each since when: one goes once it has been stale
/// [`GONE_AFTER`]; one sent again starts over.
#[derive(Default)]
pub struct Fading {
    since: Mutex<HashMap<String, Instant>>,
}

impl Fading {
    /// `rows` less those stale for [`GONE_AFTER`] by `now`.
    pub fn pass(&self, rows: Vec<StreamRow>, now: Instant) -> Vec<StreamRow> {
        let mut since = self
            .since
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        since.retain(|id, _| rows.iter().any(|r| r.stale && &r.id == id));
        rows.into_iter()
            .filter(|r| {
                !r.stale
                    || now.duration_since(*since.entry(r.id.clone()).or_insert(now)) < GONE_AFTER
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, name: &str) -> StreamRow {
        StreamRow {
            id: id.into(),
            name: name.into(),
            display_name: model::display_name(name),
            origin: "192.0.2.20".into(),
            format: "L24 48 kHz".into(),
            channels: 8,
            stale: false,
            off: false,
        }
    }

    fn stale(r: StreamRow) -> StreamRow {
        StreamRow { stale: true, ..r }
    }

    #[test]
    fn a_stream_no_longer_sent_stays_stale_a_while_then_goes() {
        let fading = Fading::default();
        let t0 = Instant::now();
        let rows = || vec![row("a", "A"), stale(row("b", "B"))];
        let names = |v: Vec<StreamRow>| v.into_iter().map(|r| r.name).collect::<Vec<_>>();
        assert_eq!(names(fading.pass(rows(), t0)), ["A", "B"]);
        assert_eq!(names(fading.pass(rows(), t0 + GONE_AFTER / 2)), ["A", "B"]);
        assert_eq!(names(fading.pass(rows(), t0 + GONE_AFTER)), ["A"]);
    }

    #[test]
    fn a_stream_sent_again_starts_over() {
        let fading = Fading::default();
        let t0 = Instant::now();
        fading.pass(vec![stale(row("b", "B"))], t0);
        fading.pass(vec![row("b", "B")], t0 + GONE_AFTER / 2);
        let back = fading.pass(vec![stale(row("b", "B"))], t0 + GONE_AFTER);
        assert_eq!(back.len(), 1, "stale again only now");
    }

    #[test]
    fn a_stream_no_longer_sent_is_not_kept_for_the_next_start() {
        let path = temp("gone");
        {
            let c = StreamCache::load(path.clone());
            c.keep(&[row("a", "A"), stale(row("b", "B"))]);
            c.settle();
        }
        let back = StreamCache::load(path).stale();
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].name, "A");
    }

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("anyway-streams-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.join(FILE)
    }

    #[test]
    fn what_is_kept_is_loaded_again_as_stale() {
        let path = temp("again");
        {
            let c = StreamCache::load(path.clone());
            c.keep(&[
                row("239.69.1.1:5004|A", "A"),
                row("239.69.1.2:5004|B\tC", "B\tC"),
            ]);
            c.settle();
        }
        let back = StreamCache::load(path).stale();
        assert_eq!(back.len(), 2);
        assert!(back.iter().all(|r| r.stale));
        assert_eq!(back[0].name, "A");
        assert_eq!(back[0].channels, 8);
        assert_eq!(
            back[1].name, "B C",
            "a tab in a name does not split the line"
        );
    }

    /// A name with a control character and a right-to-left override is kept byte for byte
    /// (a listen picks its stream by it), and only shown replaced.
    #[test]
    fn a_name_is_kept_byte_exact_and_only_shown_replaced() {
        let path = temp("exact");
        let name = "Mix\u{1}\u{202e}A";
        {
            let c = StreamCache::load(path.clone());
            c.keep(&[row("239.69.1.3:5004|M", name)]);
            c.settle();
        }
        let back = StreamCache::load(path).stale();
        assert_eq!(back[0].name.as_bytes(), name.as_bytes());
        assert_eq!(back[0].id, "239.69.1.3:5004|M");
        assert_eq!(back[0].display_name, "Mix\u{fffd}\u{fffd}A");
    }

    #[test]
    fn lines_that_are_not_rows_are_passed_over() {
        let path = temp("junk");
        std::fs::write(
            &path,
            "junk\n\t\t\t\t2\nx\ty\tz\tw\tmany\n239.69.1.1:5004|A\tA\t\t\t2\n",
        )
        .unwrap();
        let back = StreamCache::load(path).stale();
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].id, "239.69.1.1:5004|A");
    }
}
